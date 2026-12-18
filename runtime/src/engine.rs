use crate::video::Image;
use crate::{
    gpu::*,
    graph::{self, Compiled},
    weights::Weights,
};
use anyhow::{ensure, Result};
use objc2_metal::*;
use std::path::Path;
struct Slot {
    image: Buffer,
    internal: Buffer,
    feature: Buffer,
}
struct Pool {
    flow: [Buffer; 2],
    mask: [Buffer; 2],
    feat: [Buffer; 2],
    raw_flow: Buffer,
    raw_mask: Buffer,
    warped: [Buffer; 2],
    wf: [Buffer; 2],
    final_scratch: Option<FinalScratch>,
    t: Buffer,
    src_full: [Texture; 2],
    src_int: [Texture; 2],
    feature: [Texture; 2],
    warp: Warp,
}
struct FinalScratch {
    fullwarp: [Buffer; 2],
    final_flow: [Texture; 2],
}
enum Warp {
    Both,
    PerSide,
    Reference {
        stage_flow: [Texture; 2],
        stage_warp: [Texture; 2],
        stage_wf: [Texture; 2],
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    Graph,
    Pruned,
    ResizeFirst,
    Combined,
    Prep,
    CombinedPrep,
    Gather28,
    Gather32,
    Combined28,
    Combined32,
    WarpBoth,
    WarpSide,
    Combined32Both,
    Combined32Side,
    Down84,
    Down842,
    Combined84,
    Combined842,
    Early,
    EarlyPadded,
    CombinedEarly,
    CombinedEarlyPadded,
    StageOutput,
    FinalWarp,
    Output,
    PrepFusion,
    CombinedStageOutput,
    CombinedFinalWarp,
    CombinedOutput,
    CombinedPrepFusion,
    Phases,
    CombinedPhases,
}
impl Backend {
    // Small spatial grids in the first two blocks can select a different
    // reduction in MPSGraph. The later three also account for most savings.
    pub(crate) fn phase_stage(self, i: usize) -> bool {
        matches!(self, Self::Phases | Self::CombinedPhases) && (2..=4).contains(&i)
    }
    fn base(self) -> Self {
        match self {
            Self::CombinedPhases
            | Self::CombinedStageOutput
            | Self::CombinedFinalWarp
            | Self::CombinedOutput
            | Self::CombinedPrepFusion => Self::CombinedEarlyPadded,
            Self::StageOutput | Self::FinalWarp | Self::Output | Self::PrepFusion => Self::Graph,
            _ => self,
        }
    }
    pub(crate) fn stage_output(self) -> bool {
        matches!(
            self,
            Self::StageOutput
                | Self::CombinedStageOutput
                | Self::Output
                | Self::CombinedOutput
                | Self::CombinedPhases
        )
    }
    fn final_warp(self) -> bool {
        matches!(
            self,
            Self::FinalWarp
                | Self::CombinedFinalWarp
                | Self::Output
                | Self::CombinedOutput
                | Self::CombinedPhases
        )
    }
    fn fused_prep(self) -> bool {
        matches!(self, Self::PrepFusion | Self::CombinedPrepFusion)
    }

    pub(crate) fn early(self, i: usize) -> Option<usize> {
        if i >= 4 {
            return None;
        }
        match self.base() {
            Self::Early | Self::CombinedEarly => Some(if i == 0 { 15 } else { 28 }),
            Self::EarlyPadded | Self::CombinedEarlyPadded => Some(if i == 0 { 15 } else { 32 }),
            _ => None,
        }
    }
    // The loader validates the exact 16, 8, 4, 2, 1 scale schedule.
    pub(crate) fn warp_scale(self, stage: usize) -> usize {
        match self.base() {
            Self::Down84 | Self::Combined84 if matches!(stage, 1 | 2) => 16 >> stage,
            Self::Down842 | Self::Combined842 | Self::CombinedEarly | Self::CombinedEarlyPadded
                if matches!(stage, 1..=3) =>
            {
                16 >> stage
            }
            _ => 1,
        }
    }
    pub(crate) fn gather(self) -> Option<usize> {
        match self.base() {
            Self::Gather28 | Self::Combined28 => Some(28),
            Self::Gather32
            | Self::Combined32
            | Self::Combined32Both
            | Self::Combined32Side
            | Self::Combined84
            | Self::Combined842
            | Self::CombinedEarly
            | Self::CombinedEarlyPadded => Some(32),
            _ => None,
        }
    }
    fn includes_first_three(self) -> bool {
        matches!(
            self.base(),
            Self::CombinedPrep
                | Self::Combined28
                | Self::Combined32
                | Self::Combined32Both
                | Self::Combined32Side
                | Self::Combined84
                | Self::Combined842
                | Self::CombinedEarly
                | Self::CombinedEarlyPadded
        )
    }
    pub(crate) fn prunes(self) -> bool {
        self.includes_first_three() || matches!(self, Self::Pruned | Self::Combined)
    }
    pub(crate) fn resizes_first(self) -> bool {
        self.includes_first_three() || matches!(self, Self::ResizeFirst | Self::Combined)
    }
    fn caches_textures(self) -> bool {
        self.includes_first_three() || self == Self::Prep
    }
}
#[cfg(test)]
mod pruning;

pub struct Engine {
    #[cfg(test)]
    captures: Option<Vec<Vec<u16>>>,
    #[cfg(test)]
    resize_probes: Vec<[Compiled; 2]>,
    #[cfg(test)]
    gather_reference: Option<Compiled>,
    #[cfg(test)]
    early_references: Vec<Compiled>,
    backend: Backend,
    lastconv: Option<Buffer>,
    early_buffer: Option<Buffer>,
    packed: Option<(Buffer, usize)>,
    gpu: Gpu,
    pool: Pool,
    slots: [Slot; 2],
    legacy_slots: Option<[Slot; 2]>,
    head: Compiled,
    stages: Vec<Compiled>,
    add_flow: Compiled,
    add_mask: Compiled,
    cache: TextureCache,
    padded_input: Option<Image>,
    w: usize,
    h: usize,
    pw: usize,
    ph: usize,
    iw: usize,
    ih: usize,
    scale: f32,
    prev: usize,
    has_prev: bool,
    // Side 0 textures contain the current stream’s previous source slot.
    prev_prepared: bool,
    rounding: Option<[u32; 2]>,
}
/// RIFE's original HalfPrecision.floatToBits: nearest with midpoint magnitude up.
/// metal-bridge::f16 remains nearest-even; changing it would alter other ports.
pub fn timestep_half(value: f32) -> u16 {
    let b = value.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 255) as i32 - 127 + 15;
    let m = b & 0x7fffff;
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        let shift = (14 - exp) as u32;
        return sign | (((m | 0x800000) + (1 << (shift - 1))) >> shift) as u16;
    }
    if exp >= 31 {
        return sign | 0x7c00 | if m == 0 { 0 } else { (m >> 13) as u16 | 1 };
    }
    let mut m = m + 0x1000;
    let mut e = exp;
    if m & 0x800000 != 0 {
        m = 0;
        e += 1;
    }
    if e >= 31 {
        return sign | 0x7c00;
    }
    sign | ((e as u16) << 10) | (m >> 13) as u16
}
impl Engine {
    pub fn new(w: usize, h: usize, tier: &str, model: &Path, shader: &Path) -> Result<Self> {
        let backend = match std::env::var("RIFE_METAL_BACKEND").as_deref() {
            Ok("resize-first") => Backend::ResizeFirst,
            Ok("gather28") => Backend::Gather28,
            Ok("gather32") => Backend::Gather32,
            Ok("combined28") => Backend::Combined28,
            Ok("warp-both") => Backend::WarpBoth,
            Ok("warp-side") => Backend::WarpSide,
            Ok("combined32-both") => Backend::Combined32Both,
            Ok("combined32-side") => Backend::Combined32Side,
            Ok("phases") => Backend::Phases,
            Ok("combined-phases") => Backend::CombinedPhases,
            Ok("stage-output") => Backend::StageOutput,
            Ok("final-warp") => Backend::FinalWarp,
            Ok("output") => Backend::Output,
            Ok("prep-fusion") => Backend::PrepFusion,
            Ok("combined-stage-output") => Backend::CombinedStageOutput,
            Ok("combined-final-warp") => Backend::CombinedFinalWarp,
            Ok("combined-output") => Backend::CombinedOutput,
            Ok("combined-prep-fusion") => Backend::CombinedPrepFusion,
            Ok("early") => Backend::Early,
            Ok("early-padded") => Backend::EarlyPadded,
            Ok("combined-early") => Backend::CombinedEarly,
            Ok("combined-early-padded") => Backend::CombinedEarlyPadded,
            Ok("down84") => Backend::Down84,
            Ok("down842") => Backend::Down842,
            Ok("combined32-down84") => Backend::Combined84,
            Ok("combined32-down842") => Backend::Combined842,
            Ok("combined32") => Backend::Combined32,
            Ok("prep") => Backend::Prep,
            Ok("combined-prep") => Backend::CombinedPrep,
            Ok("combined") => Backend::Combined,
            Ok("pruned") => Backend::Pruned,
            Ok("graph") | Err(std::env::VarError::NotPresent) => Backend::Graph,
            _ => {
                anyhow::bail!("expected RIFE_METAL_BACKEND=graph, pruned, resize-first, combined, prep, combined-prep, gather28, gather32, combined28, combined32, warp-both, warp-side, combined32-both, combined32-side, down84, down842, combined32-down84, combined32-down842, early, early-padded, combined-early, combined-early-padded, stage-output, final-warp, output, prep-fusion, combined-stage-output, combined-final-warp, combined-output, combined-prep-fusion, phases, combined-phases")
            }
        };
        Self::new_with_backend(w, h, tier, model, shader, backend)
    }
    pub fn new_with_backend(
        w: usize,
        h: usize,
        tier: &str,
        model: &Path,
        shader: &Path,
        backend: Backend,
    ) -> Result<Self> {
        objc2::rc::autoreleasepool(|_| Self::open(w, h, tier, model, shader, backend))
    }
    fn open(
        w: usize,
        h: usize,
        tier: &str,
        model: &Path,
        shader: &Path,
        backend: Backend,
    ) -> Result<Self> {
        ensure!(
            (16..=8192).contains(&w) && (16..=4320).contains(&h),
            "unsupported image dimensions"
        );
        let (multiple, scale) = match tier {
            "hq" => (64, 1.0f32),
            "balanced" => (128, 0.5),
            "fast" => (256, 0.25),
            _ => anyhow::bail!("unknown quality tier"),
        };
        let (pw, ph) = (
            w.div_ceil(multiple) * multiple,
            h.div_ceil(multiple) * multiple,
        );
        let (iw, ih) = ((pw as f32 * scale) as usize, (ph as f32 * scale) as usize);
        let weights = Weights::load(model)?;
        let mut gpu = Gpu::new(shader)?;
        let lastconv = if backend.stage_output() {
            gpu.prepare_output()?;
            Some(gpu.buffer(iw * ih * if backend.prunes() { 5 } else { 13 } * 2, false)?)
        } else {
            None
        };
        if backend.final_warp() {
            gpu.prepare_final()?;
        }
        if backend.fused_prep() && scale != 1.0 {
            gpu.prepare_prep()?;
        }
        let fused = match backend.base() {
            Backend::WarpBoth
            | Backend::Combined32Both
            | Backend::Combined84
            | Backend::Combined842
            | Backend::CombinedEarly
            | Backend::CombinedEarlyPadded => Some(true),
            Backend::WarpSide | Backend::Combined32Side => Some(false),
            _ => None,
        };
        if let Some(both) = fused {
            gpu.prepare_warp(both)?;
        }
        if backend.warp_scale(1) > 1 {
            gpu.prepare_downsample()?;
        }
        let packed = if let Some(c) = backend.gather() {
            gpu.prepare_gather(c)?;
            Some((gpu.buffer(iw * ih * c * 2, false)?, c))
        } else {
            None
        };
        // Only one stage reads the packing buffer at a time. Stage 3
        // (half width and height) is the largest early input.
        let early_buffer = if let Some(c) = backend.early(3) {
            gpu.prepare_early(backend.warp_scale(1) > 1)?;
            Some(match &packed {
                Some((buffer, _)) => buffer.clone(),
                None => gpu.buffer(iw * ih / 4 * c * 2, false)?,
            })
        } else {
            None
        };
        let head = graph::head(&weights, iw, ih)?;
        let stages = weights
            .header
            .scale_list
            .iter()
            .enumerate()
            .map(|(i, &s)| graph::build_stage(&weights, iw, ih, i, s, backend))
            .collect::<Result<Vec<_>>>()?;
        let add_flow = graph::addition(iw, ih, 4)?;
        let add_mask = graph::addition(iw, ih, 1)?;
        let ib = |c| gpu.buffer(iw * ih * c * 2, false);
        let fb = || gpu.buffer(pw * ph * 3 * 2, false);
        let it = |f| gpu.texture(iw, ih, f, false);
        let ft = |f| gpu.texture(pw, ph, f, false);
        let slots = [0, 1].map(|_| -> Result<Slot> {
            let image = gpu.buffer(pw * ph * 6, true)?;
            let internal = if scale == 1.0 {
                image.clone()
            } else {
                gpu.buffer(iw * ih * 6, true)?
            };
            Ok(Slot {
                image,
                internal,
                feature: gpu.buffer(iw * ih * 8, true)?,
            })
        });
        let [s0, s1] = slots;
        let src_full = [
            ft(MTLPixelFormat::RGBA16Float)?,
            ft(MTLPixelFormat::RGBA16Float)?,
        ];
        let src_int = if scale == 1.0 {
            src_full.clone()
        } else {
            [
                it(MTLPixelFormat::RGBA16Float)?,
                it(MTLPixelFormat::RGBA16Float)?,
            ]
        };
        let pool = Pool {
            flow: [ib(4)?, ib(4)?],
            mask: [ib(1)?, ib(1)?],
            feat: [ib(8)?, ib(8)?],
            raw_flow: ib(4)?,
            raw_mask: ib(1)?,
            warped: [ib(3)?, ib(3)?],
            wf: [ib(4)?, ib(4)?],

            t: gpu.buffer(iw * ih * 2, true)?,
            src_full,
            src_int,
            feature: [
                it(MTLPixelFormat::RGBA16Float)?,
                it(MTLPixelFormat::RGBA16Float)?,
            ],
            warp: match fused {
                Some(true) => Warp::Both,
                Some(false) => Warp::PerSide,
                None => Warp::Reference {
                    stage_flow: [
                        it(MTLPixelFormat::RG16Float)?,
                        it(MTLPixelFormat::RG16Float)?,
                    ],
                    stage_warp: [
                        it(MTLPixelFormat::RGBA16Float)?,
                        it(MTLPixelFormat::RGBA16Float)?,
                    ],
                    stage_wf: [
                        it(MTLPixelFormat::RGBA16Float)?,
                        it(MTLPixelFormat::RGBA16Float)?,
                    ],
                },
            },
            final_scratch: if backend.final_warp() {
                None
            } else {
                Some(FinalScratch {
                    fullwarp: [fb()?, fb()?],
                    final_flow: [
                        ft(MTLPixelFormat::RG16Float)?,
                        ft(MTLPixelFormat::RG16Float)?,
                    ],
                })
            },
        };
        let cache = TextureCache::new(&gpu)?;
        let padded_input = if (w, h) != (pw, ph) {
            Some(Image::allocate(pw, ph)?)
        } else {
            None
        };
        let rounding = if scale <= 0.5 || backend.stage_output() {
            Self::probe_add(&gpu, &add_flow, iw, ih, 4)?
                .zip(Self::probe_add(&gpu, &add_mask, iw, ih, 1)?)
                .map(|(a, b)| [a, b])
        } else {
            None
        };
        ensure!(
            !backend.stage_output() || rounding.is_some(),
            "unsupported accumulation rounding"
        );
        Ok(Self {
            lastconv,
            #[cfg(test)]
            captures: None,
            #[cfg(test)]
            resize_probes: vec![],
            #[cfg(test)]
            gather_reference: None,
            #[cfg(test)]
            early_references: vec![],
            backend,
            early_buffer,
            packed,
            gpu,
            pool,
            slots: [s0?, s1?],
            legacy_slots: None,
            head,
            stages,
            add_flow,
            add_mask,
            cache,
            padded_input,
            w,
            h,
            pw,
            ph,
            iw,
            ih,
            scale,
            prev: 0,
            has_prev: false,
            prev_prepared: false,
            rounding,
        })
    }
    fn probe_add(gpu: &Gpu, exe: &Compiled, w: usize, h: usize, c: usize) -> Result<Option<u32>> {
        let count = w * h * c;
        let a = gpu.buffer(count * 2, true)?;
        let b = gpu.buffer(count * 2, true)?;
        let out = gpu.buffer(count * 2, true)?;
        let ap =
            unsafe { std::slice::from_raw_parts_mut(a.contents().as_ptr().cast::<u16>(), count) };
        let bp =
            unsafe { std::slice::from_raw_parts_mut(b.contents().as_ptr().cast::<u16>(), count) };
        let period = count.min(0x7bff * 2);
        let mut even = Vec::with_capacity(period);
        let mut away = Vec::with_capacity(period);
        for i in 0..period {
            ap[i] = ((i * 73) % 0x7bff) as u16 | if i % 2 == 0 { 0x8000 } else { 0 };
            bp[i] = ((i * 193 + 79) % 0x7bff) as u16 | if i % 3 == 0 { 0x8000 } else { 0 };
            let exact = metal_bridge::f16::to_f32(ap[i]) + metal_bridge::f16::to_f32(bp[i]);
            let e = metal_bridge::f16::from_f32(exact);
            let magnitude = metal_bridge::f16::to_f32(e).abs();
            let a = if magnitude < exact.abs()
                && e & 0x7fff < 0x7bff
                && exact.abs() == (magnitude + metal_bridge::f16::to_f32((e & 0x7fff) + 1)) / 2.0
            {
                e + 1
            } else {
                e
            };
            even.push(e);
            away.push(a);
        }
        for i in period..count {
            ap[i] = ap[i % period];
            bp[i] = bp[i % period];
        }
        let cb = gpu.command()?;
        exe.encode(
            &cb,
            &[data(&a, &[1, h, w, c]), data(&b, &[1, h, w, c])],
            &[data(&out, &[1, h, w, c])],
        );
        cb.finish()?;
        let output =
            unsafe { std::slice::from_raw_parts(out.contents().as_ptr().cast::<u16>(), count) };
        Ok(
            if output
                .iter()
                .enumerate()
                .all(|(i, &v)| v == even[i % period])
            {
                Some(0)
            } else if output
                .iter()
                .enumerate()
                .all(|(i, &v)| v == away[i % period])
            {
                Some(1)
            } else {
                None
            },
        )
    }
    /// Keep the stateless v1 ABI from changing a v2 stream's cached frame.
    /// Only image/feature slots are separate; the model, graphs and scratch pool
    /// remain shared, and each call drains its command buffers before swapping.
    pub fn isolated_pair(&mut self, a: &Image, b: &Image, phase: f32) -> Result<Image> {
        let mut legacy = match self.legacy_slots.take() {
            Some(s) => s,
            None => {
                let one = || -> Result<Slot> {
                    let image = self.gpu.buffer(self.pw * self.ph * 6, true)?;
                    let internal = if self.scale == 1.0 {
                        image.clone()
                    } else {
                        self.gpu.buffer(self.iw * self.ih * 6, true)?
                    };
                    Ok(Slot {
                        image,
                        internal,
                        feature: self.gpu.buffer(self.iw * self.ih * 8, true)?,
                    })
                };
                [one()?, one()?]
            }
        };
        let saved = (self.prev, self.has_prev);
        std::mem::swap(&mut self.slots, &mut legacy);
        self.reset();
        let result = self
            .push_pixels(a, &[])
            .and_then(|_| self.push_pixels(b, &[phase]))
            .and_then(|mut out| {
                ensure!(out.len() == 1, "unexpected pair output count");
                Ok(out.remove(0))
            });
        std::mem::swap(&mut self.slots, &mut legacy);
        self.prev = saved.0;
        self.has_prev = saved.1;
        // The isolated pair borrowed the stream's texture pool, even on error.
        self.prev_prepared = false;
        self.legacy_slots = Some(legacy);
        result
    }
    pub fn reset(&mut self) {
        self.has_prev = false;
        self.prev_prepared = false;
        self.prev = 0;
    }
    fn prep(&self, cb: &Command, slot: usize, expand: bool, input: &Texture) -> Result<()> {
        let s = &self.slots[slot];
        let g = &self.gpu;
        let p = &self.pool;
        if self.backend.fused_prep() && self.scale != 1.0 {
            g.dispatch(
                cb,
                "prepPair",
                self.pw,
                self.ph,
                &[&s.image, &s.internal],
                &[input],
                &[(2, bytes(&((self.pw / self.iw) as u32)))],
            )?;
        } else {
            g.dispatch(
                cb,
                "rifeBGRAToRGB",
                self.pw,
                self.ph,
                &[&s.image],
                &[input],
                &[],
            )?;
            if self.scale != 1.0 {
                g.dispatch(
                    cb,
                    "rifeBGRADownsampleToRGB",
                    self.iw,
                    self.ih,
                    &[&s.internal],
                    &[input],
                    &[
                        (1, bytes(&(1.0 / self.scale))),
                        (2, bytes(&[self.iw as u32, self.ih as u32])),
                    ],
                )?;
            }
        }
        self.head.encode(
            cb,
            &[data(&s.internal, &[1, self.ih, self.iw, 3])],
            &[data(&s.feature, &[1, self.ih, self.iw, 4])],
        );
        if expand {
            for (side, idx) in [self.prev, slot].into_iter().enumerate() {
                if side == 0 && self.prev_prepared {
                    continue;
                }
                let s = &self.slots[idx];
                g.dispatch(
                    cb,
                    "rifeRGBBufToRGBATex",
                    self.pw,
                    self.ph,
                    &[&s.image],
                    &[&p.src_full[side]],
                    &[],
                )?;
                // At HQ the full-size and internal textures alias each other.
                if self.scale != 1.0 || !self.backend.caches_textures() {
                    g.dispatch(
                        cb,
                        "rifeRGBBufToRGBATex",
                        self.iw,
                        self.ih,
                        &[&s.internal],
                        &[&p.src_int[side]],
                        &[],
                    )?;
                }
                g.dispatch(
                    cb,
                    "rife4ChBufToRGBATex",
                    self.iw,
                    self.ih,
                    &[&s.feature],
                    &[&p.feature[side]],
                    &[],
                )?;
            }
        }
        Ok(())
    }
    pub fn push_bgra(&mut self, bgra: &[u8], phases: &[f32]) -> Result<Vec<Vec<u8>>> {
        let image = Image::new(self.w, self.h, bgra)?;
        self.push_pixels(&image, phases)?
            .iter()
            .map(Image::bgra)
            .collect()
    }
    pub fn push_pixels(&mut self, image: &Image, phases: &[f32]) -> Result<Vec<Image>> {
        objc2::rc::autoreleasepool(|_| self.push_inner(image, phases, None))
    }
    /// Steps one phase takes in [`push_pixels_with`](Self::push_pixels_with):
    /// one per network stage.
    pub fn steps_per_phase(&self) -> usize {
        self.stages.len()
    }
    /// [`push_pixels`](Self::push_pixels) that calls `step` once the frame's
    /// features are on the GPU and again after each network stage of each
    /// phase, with the count of steps done (1 + phases ×
    /// [`steps_per_phase`](Self::steps_per_phase) in all). An error from `step` stops
    /// the push there and is returned; call [`reset`](Self::reset) afterwards,
    /// as after any failed push. Each step is its own command buffer, so a
    /// caller can stop between them (cancellation) and report real progress.
    pub fn push_pixels_with(
        &mut self,
        image: &Image,
        phases: &[f32],
        step: &mut dyn FnMut(usize) -> Result<()>,
    ) -> Result<Vec<Image>> {
        objc2::rc::autoreleasepool(|_| self.push_inner(image, phases, Some(step)))
    }
    fn push_inner(
        &mut self,
        image: &Image,
        phases: &[f32],
        mut step: Option<&mut dyn FnMut(usize) -> Result<()>>,
    ) -> Result<Vec<Image>> {
        ensure!(
            image.dimensions() == (self.w, self.h),
            "input geometry changed"
        );
        ensure!(
            phases.len() <= 16 && phases.iter().all(|&t| t.is_finite() && t > 0.0 && t < 1.0),
            "invalid phases"
        );
        let view = if let Some(padded) = &mut self.padded_input {
            #[cfg(feature = "profile")]
            let start = std::time::Instant::now();
            image.pad_into(padded)?;
            #[cfg(feature = "profile")]
            crate::gpu::profiling::host("pad", start);
            self.cache.view(padded)?
        } else {
            self.cache.view(image)?
        };
        let curr = 1 - self.prev;
        let mut cb = self.gpu.command()?;
        self.prep(
            &cb,
            curr,
            self.has_prev && !phases.is_empty(),
            &view.texture,
        )?;
        if !self.has_prev || phases.is_empty() {
            cb.finish()?;
            self.prev = curr;
            self.has_prev = true;
            self.prev_prepared = false;
            return Ok(vec![]);
        }
        // One phase without a step callback shares the features' command buffer.
        #[cfg(feature = "profile")]
        let split = crate::gpu::profiling::SPLIT.get();
        #[cfg(not(feature = "profile"))]
        let split = false;
        if phases.len() > 1 || step.is_some() || split {
            cb.finish()?;
            if let Some(step) = step.as_mut() {
                step(1)?;
            }
            cb = self.gpu.command()?;
        }
        let mut outputs = Vec::new();
        let mut first_command = Some(cb);
        for (k, &phase) in phases.iter().enumerate() {
            let cb = match first_command.take() {
                Some(cb) => cb,
                None => self.gpu.command()?,
            };
            let half = timestep_half(phase);
            unsafe {
                std::slice::from_raw_parts_mut(
                    self.pool.t.contents().as_ptr().cast::<u16>(),
                    self.iw * self.ih,
                )
                .fill(half);
            }
            let output = Image::allocate(self.pw, self.ph)?;
            let output_view = self.cache.view(&output)?;
            // Steps: the features, then each stage of each phase.
            let stages = self.stages.len();
            let base = 1 + k * stages;
            let polling = step.is_some();
            let mut stage_done = |j: usize| match step.as_mut() {
                Some(step) => step(base + j),
                None => Ok(()),
            };
            let between: Option<&mut dyn FnMut(usize) -> Result<()>> =
                polling.then_some(&mut stage_done);
            let cb = self.infer(cb, curr, &output_view.texture, between)?;
            cb.finish()?;
            #[cfg(test)]
            if let Some(mut captures) = self.captures.take() {
                captures.push(self.read_final_stage()?);
                self.captures = Some(captures);
            }
            if let Some(step) = step.as_mut() {
                step(base + stages)?;
            }
            #[cfg(feature = "profile")]
            let start = std::time::Instant::now();
            outputs.push(output.crop(self.w, self.h)?);
            #[cfg(feature = "profile")]
            crate::gpu::profiling::host("crop", start);
        }
        // Publish the new texture bindings only after every phase, callback
        // and crop succeeded. Rotate handles, never the underlying pixels.
        if self.backend.caches_textures() {
            self.pool.src_full.swap(0, 1);
            self.pool.src_int.swap(0, 1);
            self.pool.feature.swap(0, 1);
            self.prev_prepared = true;
        }
        self.prev = curr;
        Ok(outputs)
    }
    /// Encode one phase's network into `cb`. With `between`, each stage but the
    /// last is committed and waited for on its own and `between(stages done)` runs
    /// after it, so a caller can stop mid-phase; the command buffer left to finish
    /// is returned either way.
    fn infer(
        &self,
        mut cb: Command,
        curr: usize,
        output: &Texture,
        mut between: Option<&mut dyn FnMut(usize) -> Result<()>>,
    ) -> Result<Command> {
        let (g, p) = (&self.gpu, &self.pool);
        let (w, h) = (self.iw, self.ih);
        let rgb = [1, h, w, 3];
        let f4 = [1, h, w, 4];
        let mask = [1, h, w, 1];
        let f8 = [1, h, w, 8];
        let a = &self.slots[self.prev];
        let b = &self.slots[curr];
        let mut acc = 0;
        let mut feat = 0;
        for (i, stage) in self.stages.iter().enumerate() {
            let out_feat = if i == 0 { 0 } else { 1 - feat };
            let graph_inputs = || {
                if i == 0 {
                    vec![
                        data(&a.internal, &rgb),
                        data(&b.internal, &rgb),
                        data(&a.feature, &f4),
                        data(&b.feature, &f4),
                        data(&p.t, &mask),
                    ]
                } else {
                    let s = self.backend.warp_scale(i);
                    let rgb_down = [1, h / s, w / s, 3];
                    let feat_down = [1, h / s, w / s, 4];
                    vec![
                        data(&a.internal, &rgb),
                        data(&b.internal, &rgb),
                        data(&p.t, &mask),
                        data(&p.warped[0], &rgb_down),
                        data(&p.warped[1], &rgb_down),
                        data(&p.wf[0], &feat_down),
                        data(&p.wf[1], &feat_down),
                        data(&p.mask[acc], &mask),
                        data(&p.feat[feat], &f8),
                        data(&p.flow[acc], &f4),
                    ]
                }
            };
            let inputs = if let Some(c) = self.backend.early(i) {
                let dst = self.early_buffer.as_ref().unwrap();
                let scale = 16 >> i;
                let (sw, sh) = (w / scale, h / scale);
                let sources = if i == 0 {
                    [&a.internal, &b.internal, &a.feature, &b.feature]
                } else {
                    [&p.warped[0], &p.warped[1], &p.wf[0], &p.wf[1]]
                };
                g.dispatch(
                    &cb,
                    "earlyGather",
                    sw,
                    sh,
                    &[
                        sources[0],
                        sources[1],
                        sources[2],
                        sources[3],
                        &p.t,
                        &p.mask[acc],
                        &p.feat[feat],
                        &p.flow[acc],
                        dst,
                    ],
                    &[],
                    &[(9, bytes(&[sw as u32, sh as u32, scale as u32, c as u32]))],
                )?;
                #[cfg(test)]
                if let Some(reference) = self.early_references.get(i) {
                    cb.finish()?;
                    self.check_early(reference, &graph_inputs(), i)?;
                    cb = g.command()?;
                }
                vec![data(dst, &[1, sh, sw, c])]
            } else if let (4, Some((dst, c))) = (i, &self.packed) {
                g.dispatch(
                    &cb,
                    "stage4Gather",
                    w,
                    h,
                    &[
                        &p.warped[0],
                        &p.warped[1],
                        &p.wf[0],
                        &p.wf[1],
                        &p.t,
                        &p.mask[acc],
                        &p.feat[feat],
                        &p.flow[acc],
                        dst,
                    ],
                    &[],
                    &[(9, bytes(&[w as u32, h as u32]))],
                )?;
                #[cfg(feature = "profile")]
                if crate::gpu::profiling::SPLIT.get()
                    && std::env::var_os("RIFE_PROFILE_PREPACKED").is_some()
                {
                    cb.finish()?;
                    cb = g.command()?;
                }
                vec![data(dst, &[1, h, w, *c])]
            } else {
                graph_inputs()
            };
            #[cfg(test)]
            if let Some(probes) = self.resize_probes.get(i) {
                cb.finish()?;
                self.compare_resize_stage(i, probes, &inputs)?;
                cb = g.command()?;
            }
            if let Some(src) = &self.lastconv {
                let scale = 16 >> i;
                let depth = if i == 4 && self.backend.prunes() {
                    20
                } else {
                    52
                };
                let shape = if self.backend.phase_stage(i) {
                    [1, h / scale / 4, w / scale / 4, 4 * depth]
                } else {
                    [1, h / scale / 2, w / scale / 2, depth]
                };
                stage.encode(&cb, &inputs, &[data(src, &shape)]);
                #[cfg(feature = "profile")]
                if i > 0 && crate::gpu::profiling::SPLIT.get() {
                    cb.finish()?;
                    cb = g.command()?;
                }
                let next = if i == 0 { 0 } else { 1 - acc };
                g.dispatch(
                    &cb,
                    "stageOutput",
                    w,
                    h,
                    &[
                        src,
                        &p.flow[1 - next],
                        &p.mask[1 - next],
                        &p.flow[next],
                        &p.mask[next],
                        &p.feat[out_feat],
                        #[cfg(test)]
                        &p.raw_flow,
                        #[cfg(test)]
                        &p.raw_mask,
                    ],
                    &[],
                    &[
                        (8, bytes(&[w as u32, h as u32, scale as u32, depth as u32])),
                        (9, bytes(&self.rounding.unwrap())),
                        (10, bytes(&u32::from(self.backend.phase_stage(i)))),
                    ],
                )?;
                acc = next;
            } else if i == 0 {
                stage.encode(
                    &cb,
                    &inputs,
                    &[
                        data(&p.flow[0], &f4),
                        data(&p.mask[0], &mask),
                        data(&p.feat[out_feat], &f8),
                    ],
                );
            } else {
                let flow = data(&p.raw_flow, &f4);
                let raw_mask = data(&p.raw_mask, &mask);
                if self.backend.prunes() && i + 1 == self.stages.len() {
                    stage.encode(&cb, &inputs, &[flow, raw_mask]);
                } else {
                    stage.encode(
                        &cb,
                        &inputs,
                        &[flow, raw_mask, data(&p.feat[out_feat], &f8)],
                    );
                }
                #[cfg(feature = "profile")]
                if crate::gpu::profiling::SPLIT.get() {
                    cb.finish()?;
                    cb = g.command()?;
                }
                if let Some(rounding) = self.rounding {
                    g.dispatch(
                        &cb,
                        "rifeAccumulateFlowMaskRNA",
                        w,
                        h,
                        &[
                            &p.flow[acc],
                            &p.raw_flow,
                            &p.flow[1 - acc],
                            &p.mask[acc],
                            &p.raw_mask,
                            &p.mask[1 - acc],
                        ],
                        &[],
                        &[(6, bytes(&[w as u32, h as u32])), (7, bytes(&rounding))],
                    )?;
                } else {
                    self.add_flow.encode(
                        &cb,
                        &[data(&p.flow[acc], &f4), data(&p.raw_flow, &f4)],
                        &[data(&p.flow[1 - acc], &f4)],
                    );
                    self.add_mask.encode(
                        &cb,
                        &[data(&p.mask[acc], &mask), data(&p.raw_mask, &mask)],
                        &[data(&p.mask[1 - acc], &mask)],
                    );
                }
                acc = 1 - acc;
            }
            #[cfg(feature = "profile")]
            if crate::gpu::profiling::SPLIT.get() {
                cb.finish()?;
                cb = g.command()?;
            }
            feat = out_feat;
            if i + 1 == self.stages.len() {
                continue;
            }
            let scale = self.backend.warp_scale(i + 1);
            if scale > 1 {
                p.encode_downsample(g, &cb, &p.flow[acc], scale)?;
            } else {
                p.encode_warp(g, &cb, &p.flow[acc], w, h)?;
            }
            #[cfg(feature = "profile")]
            if crate::gpu::profiling::SPLIT.get() {
                cb.finish()?;
                cb = g.command()?;
            }
            if let Some(between) = between.as_mut() {
                cb.finish()?;
                between(i + 1)?;
                cb = self.gpu.command()?;
            }
        }
        let Some(FinalScratch {
            fullwarp,
            final_flow,
        }) = &p.final_scratch
        else {
            g.dispatch(
                &cb,
                "finalWarp",
                self.pw,
                self.ph,
                &[&p.flow[acc], &p.mask[acc]],
                &[&p.src_full[0], &p.src_full[1], output],
                &[(2, bytes(&[w as u32, h as u32]))],
            )?;
            return Ok(cb);
        };
        if self.scale != 1.0 {
            g.dispatch(
                &cb,
                "rifeFlowUpsampleSplit",
                self.pw,
                self.ph,
                &[&p.flow[acc]],
                &[&final_flow[0], &final_flow[1]],
                &[
                    (1, bytes(&[w as u32, h as u32])),
                    (2, bytes(&(1.0 / self.scale))),
                ],
            )?;
        } else {
            g.dispatch(
                &cb,
                "rifeFlowSplit",
                self.pw,
                self.ph,
                &[&p.flow[acc]],
                &[&final_flow[0], &final_flow[1]],
                &[],
            )?;
        }
        for side in 0..2 {
            g.dispatch(
                &cb,
                "rifeBackwardWarpToBuffer",
                self.pw,
                self.ph,
                &[&fullwarp[side]],
                &[&p.src_full[side], &final_flow[side]],
                &[(1, bytes(&[self.pw as u32, self.ph as u32]))],
            )?;
        }
        if self.scale == 1.0 {
            g.dispatch(
                &cb,
                "rifeBlendAndPack",
                self.pw,
                self.ph,
                &[&fullwarp[0], &fullwarp[1], &p.mask[acc]],
                &[output],
                &[],
            )?;
        } else {
            g.dispatch(
                &cb,
                "rifeBlendUpsampleMaskAndPack",
                self.pw,
                self.ph,
                &[&fullwarp[0], &fullwarp[1], &p.mask[acc]],
                &[output],
                &[(3, bytes(&[w as u32, h as u32]))],
            )?;
        }
        Ok(cb)
    }
}

impl Pool {
    fn encode_downsample(&self, g: &Gpu, cb: &Command, flow: &Buffer, scale: usize) -> Result<()> {
        g.dispatch(
            cb,
            "warpDownsample",
            self.src_int[0].width() / scale,
            self.src_int[0].height() / scale,
            &[
                flow,
                &self.warped[0],
                &self.wf[0],
                &self.warped[1],
                &self.wf[1],
            ],
            &[
                &self.src_int[0],
                &self.feature[0],
                &self.src_int[1],
                &self.feature[1],
            ],
            &[(5, bytes(&(scale as u32)))],
        )
    }

    fn encode_warp(&self, g: &Gpu, cb: &Command, flow: &Buffer, w: usize, h: usize) -> Result<()> {
        match &self.warp {
            Warp::Both => g.dispatch(
                cb,
                "intermediateWarp",
                w,
                h,
                &[
                    flow,
                    &self.warped[0],
                    &self.wf[0],
                    &self.warped[1],
                    &self.wf[1],
                ],
                &[
                    &self.src_int[0],
                    &self.feature[0],
                    &self.src_int[1],
                    &self.feature[1],
                ],
                &[],
            )?,
            Warp::PerSide => {
                for side in 0..2 {
                    g.dispatch(
                        cb,
                        "intermediateWarp",
                        w,
                        h,
                        &[flow, &self.warped[side], &self.wf[side]],
                        &[&self.src_int[side], &self.feature[side]],
                        &[(3, bytes(&(side as u32)))],
                    )?;
                }
            }
            Warp::Reference {
                stage_flow,
                stage_warp,
                stage_wf,
            } => {
                g.dispatch(
                    cb,
                    "rifeFlowSplit",
                    w,
                    h,
                    &[flow],
                    &[&stage_flow[0], &stage_flow[1]],
                    &[],
                )?;
                for side in 0..2 {
                    g.dispatch(
                        cb,
                        "rifeBackwardWarp",
                        w,
                        h,
                        &[],
                        &[&self.src_int[side], &stage_flow[side], &stage_warp[side]],
                        &[],
                    )?;
                    g.dispatch(
                        cb,
                        "rifeRGBATexToRGBBuf",
                        w,
                        h,
                        &[&self.warped[side]],
                        &[&stage_warp[side]],
                        &[],
                    )?;
                    g.dispatch(
                        cb,
                        "rifeBackwardWarp",
                        w,
                        h,
                        &[],
                        &[&self.feature[side], &stage_flow[side], &stage_wf[side]],
                        &[],
                    )?;
                    g.dispatch(
                        cb,
                        "rifeRGBATexTo4ChBuf",
                        w,
                        h,
                        &[&self.wf[side]],
                        &[&stage_wf[side]],
                        &[],
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn original_timestep_rounding_is_distinct_from_bridge_even_rounding() {
        let tie = f32::from_bits(0x3f001000);
        assert_eq!(super::timestep_half(tie), 0x3801);
        assert_eq!(metal_bridge::f16::from_f32(tie), 0x3800);
        assert_eq!(super::timestep_half(-tie), 0xb801);
        for h in 0..=0x3c00u16 {
            assert_eq!(super::timestep_half(metal_bridge::f16::to_f32(h)), h);
        }
    }
}
