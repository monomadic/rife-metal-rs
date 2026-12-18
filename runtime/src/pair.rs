//! Safe in-memory pair interpolation, for hosts that link this crate directly
//! (the Abner plugin). The C exports in `abi` delegate here.
use crate::{engine::Engine, video::Image};
use anyhow::{ensure, Result};

/// One loaded model and graph cache for a fixed geometry, with the streaming
/// frame features of the last pushed frame. Calls must stay on one thread.
pub struct Pair {
    engine: Engine,
    w: usize,
    h: usize,
    left: Image,
    right: Image,
}

impl Pair {
    /// Load the model for `w`×`h` frames at `tier` (`hq`, `balanced` or `fast`).
    pub fn open(w: usize, h: usize, tier: &str) -> Result<Self> {
        let (model, shader) = crate::abi::resources()?;
        Ok(Self {
            engine: Engine::new(w, h, tier, &model, &shader)?,
            w,
            h,
            left: Image::allocate(w, h)?,
            right: Image::allocate(w, h)?,
        })
    }

    /// Forget the cached frame features.
    pub fn reset(&mut self) {
        self.engine.reset();
    }

    /// GPU steps each phase of [`batch_with`](Self::batch_with) reports.
    pub fn steps_per_phase(&self) -> usize {
        self.engine.steps_per_phase()
    }

    /// Samples in one packed RGB16 frame of this geometry.
    pub fn frame_len(&self) -> usize {
        self.w * self.h * 3
    }

    /// Synthesize one frame per phase (0 < phase < 1, at most 16) between the
    /// left frame and `b`, packed RGB16 of this pair's geometry. `a: None` reuses
    /// the features of the previous successful call's `b` as the left frame.
    /// On error the cached features are discarded.
    pub fn batch(
        &mut self,
        a: Option<&[u16]>,
        b: &[u16],
        phases: &[f32],
        outputs: &mut [&mut [u16]],
    ) -> Result<()> {
        let result = self.batch_inner(a, b, phases, outputs, None);
        if result.is_err() {
            self.engine.reset();
        }
        result
    }

    /// [`batch`](Self::batch) that calls `step(0, total)` first and
    /// `step(done, total)` after each GPU step: the left frame's features (when `a` is given), the right frame's,
    /// then each network stage of each phase. `total` is fixed for the call. An error from `step`
    /// stops the batch before the next step and is returned, discarding the
    /// cached features as any failure does: how a host cancels mid-batch.
    pub fn batch_with(
        &mut self,
        a: Option<&[u16]>,
        b: &[u16],
        phases: &[f32],
        outputs: &mut [&mut [u16]],
        step: &mut dyn FnMut(usize, usize) -> Result<()>,
    ) -> Result<()> {
        let result = self.batch_inner(a, b, phases, outputs, Some(step));
        if result.is_err() {
            self.engine.reset();
        }
        result
    }

    fn batch_inner(
        &mut self,
        a: Option<&[u16]>,
        b: &[u16],
        phases: &[f32],
        outputs: &mut [&mut [u16]],
        mut step: Option<&mut dyn FnMut(usize, usize) -> Result<()>>,
    ) -> Result<()> {
        let len = self.frame_len();
        ensure!(
            b.len() == len && a.is_none_or(|a| a.len() == len),
            "frame size mismatch"
        );
        ensure!(phases.len() <= 16, "at most 16 phases per pair");
        ensure!(outputs.len() == phases.len(), "one output per phase");
        ensure!(
            outputs.iter().all(|o| o.len() == len),
            "output size mismatch"
        );
        ensure!(
            phases.iter().all(|&p| p.is_finite() && p > 0.0 && p < 1.0),
            "invalid phases"
        );
        let base = usize::from(a.is_some());
        let total = base + 1 + phases.len() * self.engine.steps_per_phase();
        if let Some(step) = step.as_mut() {
            step(0, total)?;
        }
        if let Some(a) = a {
            self.engine.reset();
            self.left.fill_rgb16(a)?;
            self.engine.push_pixels(&self.left, &[])?;
            if let Some(step) = step.as_mut() {
                step(1, total)?;
            }
        }
        #[cfg(feature = "profile")]
        let start = std::time::Instant::now();
        self.right.fill_rgb16(b)?;
        #[cfg(feature = "profile")]
        crate::gpu::profiling::host("input", start);
        let generated = match step {
            Some(step) => self
                .engine
                .push_pixels_with(&self.right, phases, &mut |done| step(base + done, total))?,
            None => self.engine.push_pixels(&self.right, phases)?,
        };
        ensure!(generated.len() == phases.len(), "unexpected output count");
        for (frame, dst) in generated.iter().zip(outputs.iter_mut()) {
            #[cfg(feature = "profile")]
            let start = std::time::Instant::now();
            frame.rgb16_into(dst)?;
            #[cfg(feature = "profile")]
            crate::gpu::profiling::host("output", start);
        }
        Ok(())
    }

    /// Interpolate one isolated pair, without touching the streaming cache.
    pub fn run(&mut self, a: &[u16], b: &[u16], phase: f32, out: &mut [u16]) -> Result<()> {
        let len = self.frame_len();
        ensure!(
            a.len() == len && b.len() == len && out.len() == len,
            "frame size mismatch"
        );
        self.left.fill_rgb16(a)?;
        self.right.fill_rgb16(b)?;
        self.engine
            .isolated_pair(&self.left, &self.right, phase)?
            .rgb16_into(out)
    }
}
