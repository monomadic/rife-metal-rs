//! Metal resources on metal-bridge's shared context; no second device/cache layer.
use anyhow::{ensure, Context as _, Result};
use metal_bridge::{shape_array, Context};
use objc2::{rc::Retained, runtime::ProtocolObject, AnyThread};
use objc2_foundation::{NSString, NSURL};
use objc2_metal::*;
use objc2_metal_performance_shaders::{MPSCommandBuffer, MPSDataType};
use objc2_metal_performance_shaders_graph::MPSGraphTensorData;
use std::{
    cell::RefCell,
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    ptr::NonNull,
};
pub type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
pub type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
pub type Pipeline = Retained<ProtocolObject<dyn MTLComputePipelineState>>;
pub struct Gpu {
    pub context: &'static Context,
    kernels: HashMap<&'static str, Pipeline>,
}
impl Gpu {
    pub fn new(path: &Path) -> Result<Self> {
        let context = Context::shared()?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(
            path.to_str().context("shader path is not UTF-8")?,
        ));
        let lib = context.device().newLibraryWithURL_error(&url)?;
        let mut kernels = HashMap::new();
        for name in [
            "rifeBGRAToRGB",
            "rifeBGRADownsampleToRGB",
            "rifeRGBBufToRGBATex",
            "rife4ChBufToRGBATex",
            "rifeFlowSplit",
            "rifeBackwardWarp",
            "rifeRGBATexToRGBBuf",
            "rifeRGBATexTo4ChBuf",
            "rifeFlowUpsampleSplit",
            "rifeBackwardWarpToBuffer",
            "rifeBlendAndPack",
            "rifeBlendUpsampleMaskAndPack",
            "rifeAccumulateFlowMaskRNA",
        ] {
            let f = lib
                .newFunctionWithName(&NSString::from_str(name))
                .context("missing shader function")?;
            kernels.insert(
                name,
                context
                    .device()
                    .newComputePipelineStateWithFunction_error(&f)?,
            );
        }
        Ok(Self { context, kernels })
    }
    pub(crate) fn prepare_gather(&mut self, channels: usize) -> Result<()> {
        ensure!(matches!(channels, 28 | 32), "invalid stage 4 input depth");
        let source = format!(
            "#define CHANNELS {channels}\n{}",
            include_str!("kernels/stage4.metal")
        );
        self.compile_kernel("stage4Gather", &source)
    }
    pub(crate) fn prepare_output(&mut self) -> Result<()> {
        let source = format!(
            "#define CAPTURE {}\n{}",
            u8::from(cfg!(test)),
            include_str!("kernels/output.metal")
        );
        self.compile_kernel("stageOutput", &source)
    }
    pub(crate) fn prepare_final(&mut self) -> Result<()> {
        self.compile_kernel("finalWarp", include_str!("kernels/final.metal"))
    }
    pub(crate) fn prepare_prep(&mut self) -> Result<()> {
        self.compile_kernel("prepPair", include_str!("kernels/prep.metal"))
    }
    pub(crate) fn prepare_early(&mut self, reduced: bool) -> Result<()> {
        let source = format!(
            "#define REDUCED {}\n{}",
            u8::from(reduced),
            include_str!("kernels/early.metal")
        );
        self.compile_kernel("earlyGather", &source)
    }
    pub(crate) fn prepare_downsample(&mut self) -> Result<()> {
        self.compile_kernel("warpDownsample", include_str!("kernels/downsample.metal"))
    }
    pub(crate) fn prepare_warp(&mut self, both: bool) -> Result<()> {
        let source = format!(
            "#define BOTH {}\n{}",
            u8::from(both),
            include_str!("kernels/warp.metal")
        );
        self.compile_kernel("intermediateWarp", &source)
    }
    fn compile_kernel(&mut self, name: &'static str, source: &str) -> Result<()> {
        let device = self.context.device();
        let lib = device.newLibraryWithSource_options_error(&NSString::from_str(source), None)?;
        let func = lib
            .newFunctionWithName(&NSString::from_str(name))
            .context(name)?;
        self.kernels.insert(
            name,
            device.newComputePipelineStateWithFunction_error(&func)?,
        );
        Ok(())
    }
    pub fn buffer(&self, bytes: usize, shared: bool) -> Result<Buffer> {
        self.context
            .device()
            .newBufferWithLength_options(
                bytes,
                if shared {
                    MTLResourceOptions::StorageModeShared
                } else {
                    MTLResourceOptions::StorageModePrivate
                },
            )
            .context("Metal buffer allocation")
    }
    pub fn texture(
        &self,
        w: usize,
        h: usize,
        format: MTLPixelFormat,
        shared: bool,
    ) -> Result<Texture> {
        let d = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                format, w, h, false,
            )
        };
        d.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite);
        d.setStorageMode(if shared {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Private
        });
        self.context
            .device()
            .newTextureWithDescriptor(&d)
            .context("Metal texture allocation")
    }
    pub fn command(&self) -> Result<Command> {
        Command::new(self.context)
    }
    // One dispatch binds independent Metal buffer, texture and constant tables.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch(
        &self,
        cb: &Command,
        name: &str,
        w: usize,
        h: usize,
        buffers: &[&Buffer],
        textures: &[&Texture],
        constants: &[(usize, &[u8])],
    ) -> Result<()> {
        unsafe {
            let pipeline = self.kernels.get(name).context("unknown shader")?;
            let mut slot = cb.encoder.borrow_mut();
            if slot.is_none() {
                *slot = Some(
                    cb.cb
                        .commandBuffer()
                        .computeCommandEncoder()
                        .context("Metal compute encoder")?,
                );
            }
            let enc = slot.as_ref().unwrap();
            enc.setComputePipelineState(pipeline);
            for (i, b) in buffers.iter().enumerate() {
                enc.setBuffer_offset_atIndex(Some(b), 0, i);
            }
            for (i, t) in textures.iter().enumerate() {
                enc.setTexture_atIndex(Some(t), i);
            }
            for &(i, bytes) in constants {
                enc.setBytes_length_atIndex(
                    NonNull::new(bytes.as_ptr().cast_mut().cast()).context("empty constant")?,
                    bytes.len(),
                    i,
                );
            }
            let x = pipeline.threadExecutionWidth();
            let y = (pipeline.maxTotalThreadsPerThreadgroup() / x).max(1);
            enc.dispatchThreadgroups_threadsPerThreadgroup(
                MTLSize {
                    width: w.div_ceil(x),
                    height: h.div_ceil(y),
                    depth: 1,
                },
                MTLSize {
                    width: x,
                    height: y,
                    depth: 1,
                },
            );
            Ok(())
        }
    }
}
pub struct Command {
    #[cfg(feature = "profile")]
    start: std::time::Instant,
    #[cfg(feature = "profile")]
    first: Retained<ProtocolObject<dyn MTLCommandBuffer>>,
    pub cb: Retained<MPSCommandBuffer>,
    encoder: RefCell<Option<Retained<ProtocolObject<dyn MTLComputeCommandEncoder>>>>,
}
impl Command {
    fn new(context: &Context) -> Result<Self> {
        let cb = context
            .queue()
            .commandBuffer()
            .context("Metal command buffer")?;
        Ok(Self {
            #[cfg(feature = "profile")]
            start: std::time::Instant::now(),
            #[cfg(feature = "profile")]
            first: cb.clone(),
            cb: unsafe { MPSCommandBuffer::commandBufferWithCommandBuffer(&cb) },
            encoder: RefCell::new(None),
        })
    }
    pub fn end_compute(&self) {
        if let Some(enc) = self.encoder.borrow_mut().take() {
            enc.endEncoding();
        }
    }
    /// The Metal buffer the next `commit` submits; MPSGraph may have replaced
    /// the original through `commitAndContinue`. Wait on this and read its
    /// status, not `cb`'s: MPSCommandBuffer only forwards those messages, and
    /// objc2 panics in debug builds on a method the class does not have.
    fn live(&self) -> Retained<ProtocolObject<dyn MTLCommandBuffer>> {
        unsafe { self.cb.rootCommandBuffer() }
    }
    pub fn finish(self) -> Result<()> {
        self.end_compute();
        #[cfg(feature = "profile")]
        let commit = std::time::Instant::now();
        let raw = self.live();
        self.cb.commit();
        raw.waitUntilCompleted();
        #[cfg(feature = "profile")]
        profiling::command(self.start, commit, &self.first, &raw);
        ensure!(
            raw.status() == MTLCommandBufferStatus::Completed,
            "Metal command failed: {:?}",
            raw.error()
        );
        Ok(())
    }
}
impl Command {
    fn drain(&mut self) {
        if let Some(enc) = self.encoder.get_mut().take() {
            enc.endEncoding();
        }
        let raw = self.live();
        if matches!(
            raw.status(),
            MTLCommandBufferStatus::NotEnqueued | MTLCommandBufferStatus::Enqueued
        ) {
            self.cb.commit();
        }
        if raw.status() != MTLCommandBufferStatus::Completed
            && raw.status() != MTLCommandBufferStatus::Error
        {
            raw.waitUntilCompleted();
        }
    }
}
impl Drop for Command {
    fn drop(&mut self) {
        // MPSGraph may commitAndContinue before a later operation fails. Drain
        // the current command before reusable input buffers can be overwritten.
        // A panic leaving a destructor during unwinding aborts the host, so
        // none may; the panic hook still reports it.
        let _ = catch_unwind(AssertUnwindSafe(|| self.drain()));
    }
}

pub fn data(buffer: &Buffer, shape: &[usize]) -> Retained<MPSGraphTensorData> {
    unsafe {
        MPSGraphTensorData::initWithMTLBuffer_shape_dataType(
            MPSGraphTensorData::alloc(),
            buffer,
            &shape_array(shape),
            MPSDataType::Float16,
        )
    }
}
pub fn bytes<T: Copy>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((v as *const T).cast(), std::mem::size_of::<T>()) }
}
pub fn region(w: usize, h: usize) -> MTLRegion {
    MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: w,
            height: h,
            depth: 1,
        },
    }
}

pub struct TextureCache(objc2_core_foundation::CFRetained<objc2_core_video::CVMetalTextureCache>);
pub struct View {
    pub texture: Texture,
    _cv: objc2_core_foundation::CFRetained<objc2_core_video::CVMetalTexture>,
    _image: crate::video::Image,
}
impl TextureCache {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        unsafe {
            let mut cache = std::ptr::null_mut();
            let status = objc2_core_video::CVMetalTextureCache::create(
                None,
                None,
                gpu.context.device(),
                None,
                NonNull::from(&mut cache),
            );
            ensure!(status == 0, "CVMetalTextureCache creation failed: {status}");
            Ok(Self(objc2_core_foundation::CFRetained::from_raw(
                NonNull::new(cache).context("null texture cache")?,
            )))
        }
    }
    pub fn view(&self, image: &crate::video::Image) -> Result<View> {
        unsafe {
            let (w, h) = image.dimensions();
            let mut raw = std::ptr::null_mut();
            let status = objc2_core_video::CVMetalTextureCache::create_texture_from_image(
                None,
                &self.0,
                &image.buffer,
                None,
                MTLPixelFormat::BGRA8Unorm,
                w,
                h,
                0,
                NonNull::from(&mut raw),
            );
            ensure!(status == 0, "CVMetalTexture view failed: {status}");
            let cv = objc2_core_foundation::CFRetained::from_raw(
                NonNull::new(raw).context("null CVMetalTexture")?,
            );
            let texture =
                objc2_core_video::CVMetalTextureGetTexture(&cv).context("no Metal texture view")?;
            Ok(View {
                texture,
                _cv: cv,
                _image: image.clone(),
            })
        }
    }
}

#[cfg(feature = "profile")]
pub mod profiling {
    use super::*;
    use std::{cell::Cell, time::Instant};
    // Only short profiling runs need retained events. Bound storage if a
    // feature-enabled library is used by a long-running host.
    type Event = (&'static str, f64, f64, f64);
    fn record(event: Event) {
        LOG.with_borrow_mut(|events| {
            if events.len() < 65536 {
                events.push(event);
            }
        });
    }
    thread_local! {
        pub static SPLIT: Cell<bool> = const { Cell::new(false) };
        static LOG: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    }
    pub fn host(name: &'static str, t: Instant) {
        record((name, t.elapsed().as_secs_f64() * 1000., 0., 0.));
    }
    pub(super) fn command(
        t: Instant,
        commit: Instant,
        first: &ProtocolObject<dyn MTLCommandBuffer>,
        raw: &ProtocolObject<dyn MTLCommandBuffer>,
    ) {
        let end = Instant::now();
        // MPSGraph can commit and continue. Include earlier buffers and gaps.
        record((
            "cmd",
            (commit - t).as_secs_f64() * 1000.,
            (end - commit).as_secs_f64() * 1000.,
            (raw.GPUEndTime() - first.GPUStartTime()) * 1000.,
        ));
    }
    pub fn dump() {
        LOG.with_borrow_mut(|l| {
            for (name, a, b, c) in l.drain(..) {
                println!("{name} {a:.5} {b:.5} {c:.5}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // These run in debug builds, where objc2 checks every message against the
    // receiver's class. No model or shader library is needed.
    const BYTES: usize = 32 << 20;

    /// A command that fills a shared buffer, which shows whether it was waited for.
    fn filling(value: u8) -> (Command, Buffer) {
        let context = Context::shared().unwrap();
        let buffer = context
            .device()
            .newBufferWithLength_options(BYTES, MTLResourceOptions::StorageModeShared)
            .unwrap();
        let command = Command::new(context).unwrap();
        fill(&command, &buffer, value);
        (command, buffer)
    }
    fn fill(command: &Command, buffer: &Buffer, value: u8) {
        let encoder = unsafe { command.cb.commandBuffer() }
            .blitCommandEncoder()
            .unwrap();
        encoder.fillBuffer_range_value(buffer, (0..BYTES).into(), value);
        encoder.endEncoding();
    }
    fn last(buffer: &Buffer) -> u8 {
        unsafe { *buffer.contents().as_ptr().cast::<u8>().add(BYTES - 1) }
    }

    #[test]
    fn finish_waits_for_the_gpu() {
        let (command, buffer) = filling(7);
        command.finish().unwrap();
        assert_eq!(last(&buffer), 7);
    }
    #[test]
    fn finish_waits_for_the_buffer_that_replaced_a_continued_one() {
        let (command, buffer) = filling(7);
        unsafe { command.cb.commitAndContinue() };
        fill(&command, &buffer, 9);
        command.finish().unwrap();
        assert_eq!(last(&buffer), 9);
    }
    #[test]
    fn drop_without_finish_drains_the_gpu() {
        let (command, buffer) = filling(7);
        drop(command);
        assert_eq!(last(&buffer), 7);
    }
    #[test]
    fn drop_while_unwinding_does_not_abort() {
        let (command, buffer) = filling(7);
        let unwound = catch_unwind(AssertUnwindSafe(move || {
            let _command = command;
            panic!("expected by this test");
        }));
        assert!(unwound.is_err());
        assert_eq!(last(&buffer), 7);
    }
}
