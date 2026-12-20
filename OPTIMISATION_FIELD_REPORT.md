# Field report: making RIFE 3× faster without changing a single pixel

*December 2026. RIFE 4.26 frame interpolation on Apple Metal, M4 Pro.
The tables and reproduce commands are in [PROFILE.md](PROFILE.md). The
checklist version of this report is [OPTIMISATION_PLAYBOOK.md](OPTIMISATION_PLAYBOOK.md).*

## The short version

- A 1080p HQ interpolated frame took **~80–88 ms**. Two days later it took
  **~25–30 ms** on the opt-in fast path. Every output byte stayed identical
  to the original, on every size and tier tested, through to a 90-second
  HEVC export.
- The model's arithmetic was never the problem. The time went into data
  movement around the arithmetic: concatenating, resizing, shuffling,
  slicing and warping full-resolution tensors between low-resolution
  convolutions.
- The largest single win, about 35 ms, came from **swapping the order of
  two operations**. No new kernel was involved.
- Requiring **bit-exact output** sounds like it would get in the way. It
  ended up driving the search: it forced the work towards algebraic
  rewrites, which are free speed with nothing to argue about, and it made
  every benchmark easy to trust.
- This applies to **multi-scale, coarse-to-fine networks run through a
  graph framework**: optical flow, frame interpolation, U-Nets,
  super-resolution heads, video restoration. It doesn't help much with
  models that are already compute-bound.

---

## 1. The model was fast and the program was slow

The first useful number was a division. From the weight shapes, the five
RIFE blocks need about **80 GFLOP** per 1080p frame. MPSGraph ran those
convolution cores at about **6.5 TFLOPS** when timed alone. That works out
to about **12 ms** of maths in an 80 ms frame.

So roughly 85% of the frame was something other than the neural network.

That is unusual. Most ML optimisation work assumes that the matmuls and
convolutions are the cost and goes after them with quantisation, better
kernels or lower precision. Any of those would have trimmed at most a
fraction of the 12 ms. The remaining 68 ms was somewhere else.

### Why RIFE is built this way

RIFE estimates motion coarse to fine. It runs five blocks at scales 16, 8,
4, 2 and 1. Each block **thinks** at low resolution: its convolutions run
at 1/(4s) of the frame. But it **talks** at full resolution. Its inputs
(warped frames, warped features, mask, recurrent features, flow) and its
outputs (flow, mask, features) all live at full resolution between stages.

As written, every stage did this:

1. Concatenate 24–28 channels **at full resolution**.
2. Downsample that tensor to the block's working size.
3. Run a few cheap low-resolution convolutions.
4. Transpose-convolve, pixel-shuffle and upsample back to full resolution.
5. Slice the result apart again.
6. Warp both source frames with the new flow (9 separate GPU dispatches
   per stage).

Arithmetic grows with the block's working pixels. Plumbing grows with
**full-resolution pixels × channels**. At scale 16 the block does almost
nothing, but it still pays for a 63 MB concatenate to get its input.

**Lesson:** in a pyramid network, the full-resolution interfaces between
levels can cost more than the levels themselves.

## 2. The best optimisation was a reorder

Look at steps 1 and 2 above: concatenate at full resolution, *then*
downsample. Bilinear resizing works on each channel independently, so
resizing and concatenating commute exactly. Resize each source first and
concatenate the small results, and you get the same bits:

| Stage | Concatenate written before | After resizing first |
|---|---:|---:|
| 0 (scale 16) | 62.7 MB | 0.24 MB |
| 1 (scale 8) | 100.3 MB | 1.57 MB |
| 2 (scale 4) | 100.3 MB | 6.27 MB |
| 3 (scale 2) | 100.3 MB | 25.07 MB |

Stages 0–3 went from **46.5 ms to 20.4 ms**. The plugin saved **34.6 ms
per frame** (+47–50% throughput), and every graph output matched bit for
bit. Nothing new was written: the change rearranged graph-builder calls.

It wasn't found with a profiler. It was found by reading the graph builder
and asking two questions of every op: *how many bytes does this write, and
does anything need it at this size?* The same questions turned up the
first win, too. The last stage computed 8 feature channels for a successor
that doesn't exist, and removing them saved 3.9 ms.

**Lesson:** before you write a faster kernel, look for linear operations
that can move past each other. Resize, slice, permute and pad commute with
concatenation and with each other. The framework won't reorder them for
you. MPSGraph didn't.

## 3. Bit-exact output as a rule, and why it helped

From Task 1 onwards, every candidate had to reproduce the original
backend's raw intermediates and final pixels **bit for bit**. It was tested
on a grid of 4 sizes × 3 tiers × 3 cached pairs × 3 phases, against both
the in-process original and an independent Swift implementation.

That sounds strict for a speed project. In practice it did three things.

- **It steered the search.** You can't hit bit-exactness by approximating,
  so the work naturally went to rewrites that are mathematically identical:
  pruning, reordering, fusing copies, and decomposing operations into exact
  equivalents. Those are the changes that cost nothing in quality and need
  no perceptual study.
- **It made the noise irrelevant to correctness.** On a desktop running a
  video player at 300% CPU, "is it still right?" never depended on a PSNR
  threshold. A byte either matches or it doesn't. That also made the final
  check simple: 2,699 midpoints of a 90-second export, compared byte for
  byte after decoding.
- **It caught the framework changing its maths.** See section 4.

**Lesson:** if your optimisation can be exact, require it to be exact. It
turns validation from a judgement call into a diff.

## 4. Changing a tensor shape can change the arithmetic

Two of the most promising ideas failed the exactness grid, and both
failures are worth knowing about.

- **Padding stage 0 from 15 to 16 channels**, with zeroed weights so the
  maths is identical on paper, matched perfectly at 1080p and 4K. At
  **128×64** it changed 6,342 output bytes. Padding stages 1–3 (28 → 32)
  was fine.
- **Replacing the transposed convolution with one 3×3 convolution** whose
  weights are zero outside each output phase passed impulse tests, then
  changed 5,166 of 19,968 values on dense input. The four-separate-2×2
  version was exact at production sizes but broke on 2×3, 2×4 and 3×4
  grids, so it was limited to stages 2–4, whose inputs are at least 4×4.

What's going on is that MPSGraph chooses its convolution algorithm by
shape, and different algorithms accumulate in different orders. "Add a
zero channel" is a numerics change if it makes the compiler pick a
different kernel.

The tiny sizes in the grid exist only to catch this. A suite that tested
only production resolution would have shipped both changes.

A related trick: Task 7's custom kernels had to accumulate flow exactly
the way MPSGraph's half-precision add does, and at lower tiers that turned
out to be round-to-nearest with ties away from zero, which is not IEEE's
default. The backend doesn't assume a rounding mode. It **probes the
framework at engine startup** and refuses to run if neither known rule
matches.

**Lesson:** treat the framework's arithmetic as something you measure, not
something you assume. Test small and odd shapes on purpose.

## 5. Doing more work and going faster

Padding stage 4's packed input from 28 to 32 channels adds **14.3%** to the
first convolution's nominal arithmetic and 16 MB of buffer. The padded
version was still **~0.9 ms faster** in 41–43 of 48 paired calls. The
packing kernel cost the same either way, so the gain is all in how MPSGraph
handles an aligned channel count.

FLOP counts don't predict speed once alignment and layout start choosing
the kernel.

## 6. The best measurement was a control, not a profile

The first proposal blamed a **14 ms** concatenate and planned big custom
fused kernels around it, with a "2.5–3×" estimate. A review of that
proposal found two problems with the evidence.

- **The section sum was inflated.** Each section ended with a GPU wait,
  which removes overlap. The sections added up to 85–96 ms, while the
  uninterrupted frame took 77–85 ms.
- **Prefix timing doesn't isolate an op.** The stage had been rebuilt one
  op at a time and the deltas subtracted. But every prefix compiles
  differently. Some prefixes got *faster* when an op was added. The 14 ms
  never reproduced (re-measured at 9.4–10.8 ms).

What replaced it was a pair of **controls**:

- A plain Metal copy kernel and a pack kernel that move **the same 234 MB**
  as stage 4's input. They took about **1.5 ms** (~150 GB/s). MPSGraph took
  about 10 ms for the same job.
- A "prepacked" run that feeds stage 4 a ready-made input. It saved
  8.5–10.8 ms in isolation.

Those two numbers settled whether a gather kernel was worth writing, and it
then delivered +18–20%. The revised plan also moved the three no-shader
changes to the front. Together they gave **1.6×** before any custom kernel
existed.

**Lesson:** when profiler attribution is murky (here there was no GPU
trace available at all), build a control that does the same job the dumb
way, and compare against that.

## 7. Benchmarking on a busy machine

Every timing was taken on a working desktop. The same unchanged baseline
measured anywhere from **77 to 128 ms** depending on the run. Comparing
absolute numbers across runs would have been meaningless. Three habits made
the results usable anyway:

- **One warm process per variant, called in interleaved, balanced order**
  (a Latin square) on identical inputs. Load affects all variants equally
  within a round.
- **Report paired statistics**: the median paired saving and wins out of N,
  not just means. "48/48 wins, median 7.4 ms" survives a noisy machine. A
  mean doesn't.
- **Measure each change alone and stacked.** Fusing the warp with the
  downsample gave +44% alone but only +3% on top of the reorder, because
  both removed the same traffic. Without both numbers, the change would
  have been massively oversold.

Changes whose sign flipped between runs (texture-prep reuse at 4K) stayed
opt-in. Rejected and inconclusive results were written down along with the
wins.

## 8. Swapping a costly op for an exact equivalent

The transposed convolution (4×4, stride 2) looked expensive for its
arithmetic. Its prefix delta implied about 1–1.2 TFLOPS against 6.5 for
ordinary convolutions, which by section 6's own rule was a lead, not a
measurement.
Writing out the index mapping (input *x*, tap *k* → output 2*x* + *k* − 1)
shows that each output phase is an ordinary **2×2 convolution** with
reordered weights and asymmetric padding. Four of them, interleaved, are
the transpose.

That gained +10–17% with no hand-written convolution. It's the classic
sub-pixel convolution identity, but section 4 explains why only the
four-separate-convolutions form survived, and only from stage 2 on.

---

## Where this approach applies

**It works well when:**

- The network is **multi-scale or pyramidal**, with full-resolution
  interfaces between low-resolution compute: optical flow (PWC-style,
  RAFT-style), frame interpolation (RIFE, IFNet, FILM), U-Nets with skip
  concatenations, super-resolution with pixel shuffle, video denoising and
  restoration with warps.
- It runs through a **graph framework** (MPSGraph, Core ML, TensorRT, ONNX
  Runtime, XLA) that is excellent at convolutions and unremarkable at
  layout, concatenation and resampling glue.
- The **arithmetic/time ratio is low**. Do the FLOP division first: if the
  convolutions explain less than about half the wall time, the glue is
  where the gains are.
- You have, or can keep, a **reference implementation**, so exactness is a
  test you can run rather than a hope.
- The output is **pixels or tensors you can compare byte for byte**.

**It does little when:**

- The model is **compute-bound**: large transformers, big-batch
  inference, wide convolutions at one resolution. There the standard tools
  (quantisation, better kernels, lower precision) are the right ones.
- Small numerical differences are acceptable anyway. You'd still use the
  reorders, but you may get more from approximate methods.
- The framework already fuses and reorders this glue well. Check with a
  copy-kernel control before assuming it doesn't.

## What isn't verified yet

- Everything was measured on one M4 Pro, macOS 26.5, under desktop load.
  There is no idle baseline and no Metal System Trace.
- Exactness is proven only for this device, OS and test grid. Another GPU
  or MPSGraph version may choose different arithmetic for the changed
  shapes.
- The multi-clip quality suite wasn't run. Because the output is
  bit-identical, that is a preservation check, not a quality claim.
- The default backend is still `graph`. The fast path is
  `RIFE_METAL_BACKEND=combined-phases`.
