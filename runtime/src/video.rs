#![allow(deprecated)] // Synchronous asset properties preserve the reference's metadata contract.
use anyhow::{bail, ensure, Context, Result};
use objc2::{rc::Retained, runtime::AnyObject, AnyThread};
use objc2_av_foundation::*;
use objc2_core_foundation::CGAffineTransform;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_core_media::*;
use objc2_core_video::*;
use objc2_foundation::*;
use objc2_video_toolbox::*;
use std::{
    ffi::c_void,
    path::Path,
    ptr::{self, NonNull},
    time::Instant,
};
pub type Dictionary = NSDictionary<NSString, AnyObject>;
pub fn dict(items: &[(&NSString, &AnyObject)]) -> Retained<Dictionary> {
    let (keys, values): (Vec<_>, Vec<_>) = items.iter().copied().unzip();
    NSDictionary::from_slices(&keys, &values)
}
pub(crate) unsafe fn cf_dict(d: &Dictionary) -> &CFDictionary {
    &*(d as *const Dictionary).cast()
}
pub(crate) unsafe fn ns_cf(s: &CFString) -> &NSString {
    &*(s as *const CFString).cast()
}
fn url(p: &Path) -> Result<Retained<NSURL>> {
    Ok(NSURL::fileURLWithPath(&NSString::from_str(
        p.to_str().context("path must be UTF-8")?,
    )))
}
pub fn numeric(t: CMTime) -> bool {
    t.timescale > 0
        && t.flags.contains(CMTimeFlags::Valid)
        && !t.flags.intersects(
            CMTimeFlags::PositiveInfinity | CMTimeFlags::NegativeInfinity | CMTimeFlags::Indefinite,
        )
        && t.epoch == 0
}
pub fn time_cmp(a: CMTime, b: CMTime) -> std::cmp::Ordering {
    (i128::from(a.value) * i128::from(b.timescale))
        .cmp(&(i128::from(b.value) * i128::from(a.timescale)))
}
pub fn time(value: i64, scale: i32) -> CMTime {
    CMTime {
        value,
        timescale: scale,
        flags: CMTimeFlags::Valid,
        epoch: 0,
    }
}
#[derive(Clone)]
pub struct Image {
    pub buffer: CFRetained<CVPixelBuffer>,
    pub pts: CMTime,
    pub duration: CMTime,
}
// Pixel buffers are immutable between explicit base-address locks; ownership is retained across the bounded decode queue.
unsafe impl Send for Image {}
struct PixelLock<'a> {
    buffer: &'a CVPixelBuffer,
    flags: CVPixelBufferLockFlags,
}
impl Drop for PixelLock<'_> {
    fn drop(&mut self) {
        unsafe {
            CVPixelBufferUnlockBaseAddress(self.buffer, self.flags);
        }
    }
}
impl Image {
    pub fn allocate(w: usize, h: usize) -> Result<Self> {
        unsafe {
            ensure!(
                w > 0 && h > 0 && w <= 8192 && h <= 8192,
                "invalid pixel dimensions"
            );
            let empty = dict(&[]);
            let yes = NSNumber::new_bool(true);
            let attrs = dict(&[
                (ns_cf(kCVPixelBufferIOSurfacePropertiesKey), empty.as_ref()),
                (ns_cf(kCVPixelBufferMetalCompatibilityKey), yes.as_ref()),
            ]);
            let mut raw = ptr::null_mut();
            let status = CVPixelBufferCreate(
                None,
                w,
                h,
                kCVPixelFormatType_32BGRA,
                Some(cf_dict(&attrs)),
                NonNull::from(&mut raw),
            );
            ensure!(status == 0, "pixel allocation failed: {status}");
            Ok(Self {
                buffer: CFRetained::from_raw(NonNull::new(raw).context("null pixel buffer")?),
                pts: time(0, 1),
                duration: time(0, 1),
            })
        }
    }
    pub fn dimensions(&self) -> (usize, usize) {
        (
            CVPixelBufferGetWidth(&self.buffer),
            CVPixelBufferGetHeight(&self.buffer),
        )
    }
    pub fn read<R>(&self, f: impl FnOnce(&[u8], usize) -> R) -> Result<R> {
        unsafe {
            ensure!(
                CVPixelBufferGetPixelFormatType(&self.buffer) == kCVPixelFormatType_32BGRA,
                "expected BGRA"
            );
            let flags = CVPixelBufferLockFlags::ReadOnly;
            ensure!(
                CVPixelBufferLockBaseAddress(&self.buffer, flags) == 0,
                "pixel read lock failed"
            );
            let _lock = PixelLock {
                buffer: &self.buffer,
                flags,
            };
            let pitch = CVPixelBufferGetBytesPerRow(&self.buffer);
            let h = CVPixelBufferGetHeight(&self.buffer);
            let raw = CVPixelBufferGetBaseAddress(&self.buffer);
            ensure!(!raw.is_null(), "no pixel address");
            Ok(f(std::slice::from_raw_parts(raw.cast(), pitch * h), pitch))
        }
    }
    fn write<R>(&mut self, f: impl FnOnce(&mut [u8], usize) -> R) -> Result<R> {
        unsafe {
            let flags = CVPixelBufferLockFlags::empty();
            ensure!(
                CVPixelBufferLockBaseAddress(&self.buffer, flags) == 0,
                "pixel write lock failed"
            );
            let _lock = PixelLock {
                buffer: &self.buffer,
                flags,
            };
            let pitch = CVPixelBufferGetBytesPerRow(&self.buffer);
            let h = CVPixelBufferGetHeight(&self.buffer);
            let raw = CVPixelBufferGetBaseAddress(&self.buffer);
            ensure!(!raw.is_null(), "no pixel address");
            Ok(f(
                std::slice::from_raw_parts_mut(raw.cast(), pitch * h),
                pitch,
            ))
        }
    }
    pub fn new(w: usize, h: usize, bgra: &[u8]) -> Result<Self> {
        ensure!(bgra.len() == w * h * 4, "invalid image length");
        let mut out = Self::allocate(w, h)?;
        out.write(|dst, pitch| {
            use rayon::prelude::*;
            dst.par_chunks_mut(pitch).enumerate().for_each(|(y, row)| {
                row[..w * 4].copy_from_slice(&bgra[y * w * 4..(y + 1) * w * 4])
            });
        })?;
        Ok(out)
    }
    pub fn bgra(&self) -> Result<Vec<u8>> {
        let (w, h) = self.dimensions();
        let mut out = vec![0; w * h * 4];
        self.read(|src, pitch| {
            use rayon::prelude::*;
            out.par_chunks_mut(w * 4)
                .enumerate()
                .for_each(|(y, row)| row.copy_from_slice(&src[y * pitch..y * pitch + w * 4]));
        })?;
        Ok(out)
    }
    pub fn rgb16_into(&self, out: &mut [u16]) -> Result<()> {
        let (w, h) = self.dimensions();
        ensure!(out.len() == w * h * 3, "invalid RGB16 output length");
        self.read(|src, pitch| {
            use rayon::prelude::*;
            out.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
                for (x, p) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let i = y * pitch + x * 4;
                    p[0] = u16::from(src[i + 2]) * 257;
                    p[1] = u16::from(src[i + 1]) * 257;
                    p[2] = u16::from(src[i]) * 257;
                }
            });
        })
    }
    pub fn fill_rgb16(&mut self, rgb: &[u16]) -> Result<()> {
        let (w, h) = self.dimensions();
        ensure!(rgb.len() == w * h * 3, "invalid RGB16 input length");
        self.write(|dst, pitch| {
            use rayon::prelude::*;
            dst.par_chunks_mut(pitch).enumerate().for_each(|(y, row)| {
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    row[x * 4] = ((u32::from(rgb[i + 2]) + 128) / 257) as u8;
                    row[x * 4 + 1] = ((u32::from(rgb[i + 1]) + 128) / 257) as u8;
                    row[x * 4 + 2] = ((u32::from(rgb[i]) + 128) / 257) as u8;
                    row[x * 4 + 3] = 255;
                }
            });
        })
    }
    pub fn pad_into(&self, out: &mut Self) -> Result<()> {
        let (w, h) = self.dimensions();
        let (ow, oh) = out.dimensions();
        ensure!(ow >= w && oh >= h, "invalid padding");
        self.read(|src, pitch| {
            out.write(|dst, dpitch| {
                // Row copies are memory-bound. Keep them on the caller rather
                // than waking the Rayon pool for every video frame.
                for (y, row) in dst.chunks_mut(dpitch).enumerate() {
                    let source = &src[y.min(h - 1) * pitch..y.min(h - 1) * pitch + w * 4];
                    row[..w * 4].copy_from_slice(source);
                    for x in w..ow {
                        row[x * 4..x * 4 + 4].copy_from_slice(&source[(w - 1) * 4..w * 4]);
                    }
                }
            })
        })??;
        Ok(())
    }
    pub fn crop(&self, w: usize, h: usize) -> Result<Self> {
        let (sw, sh) = self.dimensions();
        ensure!(w <= sw && h <= sh, "invalid crop");
        if (w, h) == (sw, sh) {
            return Ok(self.clone());
        }
        let mut out = Self::allocate(w, h)?;
        self.read(|src, pitch| {
            out.write(|dst, dpitch| {
                // Row copies are memory-bound. Keep them on the caller rather
                // than waking the Rayon pool for every video frame.
                for (y, row) in dst.chunks_mut(dpitch).enumerate() {
                    row[..w * 4].copy_from_slice(&src[y * pitch..y * pitch + w * 4])
                }
            })
        })??;
        Ok(out)
    }
}

#[derive(Clone)]
pub struct Info {
    pub w: usize,
    pub h: usize,
    pub fps: f64,
    pub end: CMTime,
    pub transform: CGAffineTransform,
}
struct Callback {
    pending: Vec<Image>,
    error: i32,
}
unsafe extern "C-unwind" fn decoded(
    _: *mut c_void,
    source: *mut c_void,
    status: i32,
    _: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    pts: CMTime,
    duration: CMTime,
) {
    let s = &mut *source.cast::<Callback>();
    if status != 0 || image.is_null() || !numeric(pts) {
        s.error = if status == 0 { -1 } else { status };
        return;
    }
    s.pending.push(Image {
        buffer: CFRetained::retain(NonNull::new(image).unwrap()),
        pts,
        duration,
    });
}
pub struct Decoder {
    pub info: Info,
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    session: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
    packet: Option<Retained<CMSampleBuffer>>,
    callback: Box<Callback>,
    ended: bool,
    last: Option<CMTime>,
    pub hardware: bool,
    pub seconds: f64,
}
impl Decoder {
    pub fn open(path: &Path) -> Result<Self> {
        unsafe {
            let asset = AVURLAsset::URLAssetWithURL_options(url(path)?.as_ref(), None);
            let tracks = asset.tracksWithMediaType(AVMediaTypeVideo.context("video media type")?);
            let track = tracks.firstObject().context("no video track")?;
            let descriptions = track.formatDescriptions();
            let first = descriptions.firstObject().context("no video format")?;
            let format: &CMFormatDescription = &*(Retained::as_ptr(&first).cast());
            let codec = format.media_sub_type();
            ensure!(
                codec == kCMVideoCodecType_H264 || codec == kCMVideoCodecType_HEVC,
                "input must be H.264 or HEVC (hvc1)"
            );
            let dimensions = CMVideoFormatDescriptionGetDimensions(format);
            ensure!(
                dimensions.width > 0
                    && dimensions.height > 0
                    && dimensions.width % 2 == 0
                    && dimensions.height % 2 == 0,
                "input dimensions must be positive and even"
            );
            let ext = format.extensions().context("missing format extensions")?;
            let ext: &Dictionary = &*((&*ext as *const CFDictionary).cast());
            let get = |key: &CFString| -> Result<Retained<NSString>> {
                match ext.objectForKey(ns_cf(key)) {
                    Some(v) => v
                        .downcast::<NSString>()
                        .map_err(|_| anyhow::anyhow!("invalid color metadata")),
                    None => Ok(NSString::from_str("ITU_R_709_2")),
                }
            };
            let prim = get(kCMFormatDescriptionExtension_ColorPrimaries)?;
            let transfer = get(kCMFormatDescriptionExtension_TransferFunction)?;
            let matrix = get(kCMFormatDescriptionExtension_YCbCrMatrix)?;
            ensure!(
                prim.to_string() == "ITU_R_709_2"
                    && transfer.to_string() == "ITU_R_709_2"
                    && matrix.to_string() == "ITU_R_709_2",
                "only BT.709 SDR is supported; HDR/other color spaces require explicit conversion"
            );
            if let Some(aspect) =
                ext.objectForKey(ns_cf(kCMFormatDescriptionExtension_PixelAspectRatio))
            {
                let aspect = aspect
                    .downcast::<NSDictionary>()
                    .map_err(|_| anyhow::anyhow!("invalid aspect metadata"))?;
                let aspect: &Dictionary = &*((&*aspect as *const NSDictionary).cast());
                let h = aspect.objectForKey(ns_cf(
                    kCMFormatDescriptionKey_PixelAspectRatioHorizontalSpacing,
                ));
                let v = aspect.objectForKey(ns_cf(
                    kCMFormatDescriptionKey_PixelAspectRatioVerticalSpacing,
                ));
                if let (Some(h), Some(v)) = (h, v) {
                    ensure!(
                        h.downcast::<NSNumber>()
                            .map_err(|_| anyhow::anyhow!("invalid aspect ratio"))?
                            .as_f64()
                            == v.downcast::<NSNumber>()
                                .map_err(|_| anyhow::anyhow!("invalid aspect ratio"))?
                                .as_f64(),
                        "non-square pixels are unsupported"
                    );
                }
            }
            let range = track.timeRange();
            let end = CMTimeRangeGetEnd(range);
            let info = Info {
                w: dimensions.width as usize,
                h: dimensions.height as usize,
                fps: track.nominalFrameRate() as f64,
                end,
                transform: track.preferredTransform(),
            };
            let reader = AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), &asset)?;
            let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &track, None,
            );
            output.setAlwaysCopiesSampleData(false);
            ensure!(
                reader.canAddOutput(&output),
                "cannot add compressed reader output"
            );
            reader.addOutput(&output);
            ensure!(
                reader.startReading(),
                "cannot start video reader: {:?}",
                reader.error()
            );
            let packet = Self::packet(&output);
            let format = packet
                .as_ref()
                .and_then(|p| p.format_description())
                .unwrap_or_else(|| CFRetained::retain(NonNull::from(format)));
            let spec = dict(&[(
                ns_cf(kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder),
                NSNumber::new_bool(true).as_ref(),
            )]);
            let empty = dict(&[]);
            let attrs = dict(&[
                (
                    ns_cf(kCVPixelBufferPixelFormatTypeKey),
                    NSNumber::new_u32(kCVPixelFormatType_32BGRA).as_ref(),
                ),
                (ns_cf(kCVPixelBufferIOSurfacePropertiesKey), empty.as_ref()),
            ]);
            let cb = VTDecompressionOutputCallbackRecord {
                decompressionOutputCallback: Some(decoded),
                decompressionOutputRefCon: ptr::null_mut(),
            };
            let mut session = ptr::null_mut();
            let status = VTDecompressionSessionCreate(
                None,
                &format,
                Some(cf_dict(&spec)),
                Some(cf_dict(&attrs)),
                &cb,
                NonNull::from(&mut session),
            );
            ensure!(
                status == 0,
                "hardware decoder unavailable ({status}); no software fallback"
            );
            Ok(Self {
                info,
                reader,
                output,
                session: CFRetained::from_raw(NonNull::new(session).context("null decoder")?),
                format,
                packet,
                callback: Box::new(Callback {
                    pending: vec![],
                    error: 0,
                }),
                ended: false,
                last: None,
                hardware: false,
                seconds: 0.0,
            })
        }
    }
    unsafe fn packet(output: &AVAssetReaderTrackOutput) -> Option<Retained<CMSampleBuffer>> {
        while let Some(p) = output.copyNextSampleBuffer() {
            if p.num_samples() > 0 {
                return Some(p);
            }
        }
        None
    }
    pub fn read_frame(&mut self) -> Result<Option<Image>> {
        unsafe {
            loop {
                self.callback.pending.sort_by(|a, b| time_cmp(a.pts, b.pts));
                if let Some(first) = self.callback.pending.first() {
                    let dts = self.packet.as_ref().map(|p| p.output_decode_time_stamp());
                    let safe = self.ended
                        || dts.is_some_and(|d| numeric(d) && time_cmp(first.pts, d).is_lt())
                        || (!dts.is_some_and(numeric) && self.callback.pending.len() > 16);
                    if safe {
                        let image = self.callback.pending.remove(0);
                        ensure!(
                            self.last
                                .is_none_or(|last| time_cmp(last, image.pts).is_lt()),
                            "non-increasing video PTS"
                        );
                        self.last = Some(image.pts);
                        return Ok(Some(image));
                    }
                }
                if self.ended {
                    return Ok(None);
                }
                let Some(packet) = self.packet.take() else {
                    ensure!(
                        self.reader.status() == AVAssetReaderStatus::Completed,
                        "video reader failed: {:?}",
                        self.reader.error()
                    );
                    self.ended = true;
                    continue;
                };
                let format = packet
                    .format_description()
                    .context("sample without format")?;
                ensure!(
                    CMFormatDescriptionEqual(Some(&format), Some(&self.format)),
                    "midstream format change is unsupported"
                );
                let start = Instant::now();
                let old_len = self.callback.pending.len();
                let status = VTDecompressionSessionDecodeFrame(
                    &self.session,
                    &packet,
                    VTDecodeFrameFlags::empty(),
                    (&mut *self.callback as *mut Callback).cast(),
                    ptr::null_mut(),
                );
                self.seconds += start.elapsed().as_secs_f64();
                ensure!(
                    status == 0 && self.callback.error == 0,
                    "hardware decode failed ({status}, {})",
                    self.callback.error
                );
                for f in &mut self.callback.pending[old_len..] {
                    if !numeric(f.duration) {
                        f.duration = packet.output_duration();
                    }
                }
                if !self.hardware {
                    let mut value: *mut c_void = ptr::null_mut();
                    let status = VTSessionCopyProperty(
                        &self.session,
                        kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder,
                        None,
                        (&mut value as *mut *mut c_void).cast(),
                    );
                    ensure!(
                        status == 0 && !value.is_null(),
                        "cannot verify hardware decoder"
                    );
                    let n = Retained::<NSNumber>::from_raw(value.cast())
                        .context("missing decoder property")?;
                    ensure!(n.as_bool(), "decoder did not confirm hardware acceleration");
                    self.hardware = true;
                }
                ensure!(
                    self.callback.pending.len() <= 32,
                    "excessive frame reordering"
                );
                self.packet = Self::packet(&self.output);
            }
        }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            self.reader.cancelReading();
            VTDecompressionSessionInvalidate(&self.session);
        }
    }
}
pub enum Writer {
    Hardware(HardwareWriter),
    Av1(Av1Writer),
}
impl Writer {
    pub fn open(c: &serde_json::Value, info: &Info) -> Result<Self> {
        let video = Path::new(c["video"].as_str().context("video path")?);
        if c["codec"] == "av1" {
            Ok(Self::Av1(Av1Writer::open(c, info)?))
        } else {
            Ok(Self::Hardware(HardwareWriter::open(c, info, video)?))
        }
    }
    pub fn append(&mut self, image: &Image, at: CMTime) -> Result<()> {
        match self {
            Self::Hardware(w) => w.append(image, at),
            Self::Av1(w) => w.append(image),
        }
    }
    pub fn finish(&mut self, end: CMTime) -> Result<()> {
        match self {
            Self::Hardware(w) => w.finish(end),
            Self::Av1(w) => w.finish(),
        }
    }
}
pub struct HardwareWriter {
    writer: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    finished: bool,
}
fn rate(c: &serde_json::Value) -> Result<(i32, i64)> {
    let s = c["fps"].as_str().context("output rate")?;
    let mut p = s.split('/');
    let n = p.next().context("rate numerator")?.parse()?;
    let d = p.next().unwrap_or("1").parse()?;
    ensure!(n > 0 && d > 0 && p.next().is_none(), "invalid output rate");
    Ok((n, d))
}
impl HardwareWriter {
    fn open(c: &serde_json::Value, info: &Info, path: &Path) -> Result<Self> {
        unsafe {
            let hevc = c["codec"] == "hevc";
            let codec = if hevc {
                "hvc1"
            } else {
                match c["prores_profile"].as_str().context("ProRes profile")? {
                    "proxy" => "apco",
                    "lt" => "apcs",
                    "standard" => "apcn",
                    "hq" => "apch",
                    "4444" => "ap4h",
                    "xq" => "ap4x",
                    _ => bail!("unknown ProRes profile"),
                }
            };
            let writer = AVAssetWriter::initWithURL_fileType_error(
                AVAssetWriter::alloc(),
                url(path)?.as_ref(),
                AVFileTypeQuickTimeMovie.context("MOV file type")?,
            )?;
            let color = dict(&[
                (
                    AVVideoColorPrimariesKey.context("color key")?,
                    NSString::from_str("ITU_R_709_2").as_ref(),
                ),
                (
                    AVVideoTransferFunctionKey.context("transfer key")?,
                    NSString::from_str("ITU_R_709_2").as_ref(),
                ),
                (
                    AVVideoYCbCrMatrixKey.context("matrix key")?,
                    NSString::from_str("ITU_R_709_2").as_ref(),
                ),
            ]);
            let codec = NSString::from_str(codec);
            let width = NSNumber::new_usize(info.w);
            let height = NSNumber::new_usize(info.h);
            let spec = dict(&[(
                ns_cf(kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder),
                NSNumber::new_bool(true).as_ref(),
            )]);
            let (n, d) = rate(c)?;
            let compression = dict(&[
                (
                    AVVideoAverageBitRateKey.context("bitrate key")?,
                    NSNumber::new_i64(
                        (c["mbps"].as_f64().unwrap_or_else(|| {
                            (20.0 * info.w as f64 * info.h as f64 / (1920.0 * 1080.0)).max(2.0)
                        }) * 1e6) as i64,
                    )
                    .as_ref(),
                ),
                (
                    AVVideoExpectedSourceFrameRateKey.context("frame rate key")?,
                    NSNumber::new_f64(n as f64 / d as f64).as_ref(),
                ),
                (
                    AVVideoMaxKeyFrameIntervalDurationKey.context("keyframe interval key")?,
                    NSNumber::new_i32(2).as_ref(),
                ),
            ]);
            let mut items = vec![
                (
                    AVVideoCodecKey.context("codec key")?,
                    codec.as_ref() as &AnyObject,
                ),
                (AVVideoWidthKey.context("width key")?, width.as_ref()),
                (AVVideoHeightKey.context("height key")?, height.as_ref()),
                (
                    AVVideoColorPropertiesKey.context("color properties key")?,
                    color.as_ref(),
                ),
                (
                    AVVideoEncoderSpecificationKey.context("encoder specification key")?,
                    spec.as_ref(),
                ),
            ];
            if hevc {
                items.push((
                    AVVideoCompressionPropertiesKey.context("compression key")?,
                    compression.as_ref(),
                ));
            }
            let settings = dict(&items);
            let video = AVMediaTypeVideo.context("video media type")?;
            ensure!(
                writer.canApplyOutputSettings_forMediaType(Some(&settings), video),
                "hardware encoder rejects output settings"
            );
            let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                video,
                Some(&settings),
            );
            input.setExpectsMediaDataInRealTime(false);
            input.setMediaTimeScale(n);
            input.setTransform(info.transform);
            let empty = dict(&[]);
            let attrs = dict(&[
                (
                    ns_cf(kCVPixelBufferPixelFormatTypeKey),
                    NSNumber::new_u32(kCVPixelFormatType_32BGRA).as_ref(),
                ),
                (ns_cf(kCVPixelBufferWidthKey), width.as_ref()),
                (ns_cf(kCVPixelBufferHeightKey), height.as_ref()),
                (ns_cf(kCVPixelBufferIOSurfacePropertiesKey), empty.as_ref()),
            ]);
            let adaptor=AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(&input,Some(&attrs));
            ensure!(writer.canAddInput(&input), "cannot add writer input");
            writer.addInput(&input);
            ensure!(
                writer.startWriting(),
                "hardware encoder unavailable: {:?}; no software fallback",
                writer.error()
            );
            writer.startSessionAtSourceTime(time(0, 1));
            Ok(Self {
                writer,
                input,
                adaptor,
                finished: false,
            })
        }
    }
    fn append(&mut self, image: &Image, at: CMTime) -> Result<()> {
        unsafe {
            while !self.input.isReadyForMoreMediaData() {
                ensure!(
                    self.writer.status() == AVAssetWriterStatus::Writing,
                    "encoder stopped: {:?}",
                    self.writer.error()
                );
                std::thread::sleep(std::time::Duration::from_micros(500));
            }
            ensure!(
                self.adaptor
                    .appendPixelBuffer_withPresentationTime(&image.buffer, at),
                "encoder append failed: {:?}",
                self.writer.error()
            );
            Ok(())
        }
    }
    fn finish(&mut self, end: CMTime) -> Result<()> {
        unsafe {
            self.writer.endSessionAtSourceTime(end);
            self.input.markAsFinished();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let done = block2::RcBlock::new(move || {
                let _ = tx.send(());
            });
            self.writer.finishWritingWithCompletionHandler(&done);
            rx.recv().context("writer completion stopped")?;
            ensure!(
                self.writer.status() == AVAssetWriterStatus::Completed,
                "encoder finish failed: {:?}",
                self.writer.error()
            );
            self.finished = true;
            Ok(())
        }
    }
}
impl Drop for HardwareWriter {
    fn drop(&mut self) {
        if !self.finished {
            unsafe {
                self.writer.cancelWriting();
            }
        }
    }
}
pub struct Av1Writer {
    child: std::process::Child,
    pipe: Option<std::process::ChildStdin>,
    log: std::path::PathBuf,
    finished: bool,
}
impl Av1Writer {
    fn open(c: &serde_json::Value, info: &Info) -> Result<Self> {
        use std::process::{Command, Stdio};
        let (n, d) = rate(c)?;
        let t = info.transform;
        let angle = -t.b.atan2(t.a) * 180.0 / std::f64::consts::PI;
        ensure!(
            (t.a * t.d - t.b * t.c - 1.0).abs() < 0.001
                && (t.a.hypot(t.b) - 1.0).abs() < 0.001
                && (angle / 90.0 - (angle / 90.0).round()).abs() < 0.001,
            "AV1 supports right-angle rotation only"
        );
        let log = Path::new(c["directory"].as_str().context("working directory")?).join("av1.log");
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "warning",
                "-nostdin",
                "-y",
                "-f",
                "rawvideo",
                "-pixel_format",
                "bgra",
                "-video_size",
                &format!("{}x{}", info.w, info.h),
                "-framerate",
                &format!("{n}/{d}"),
                "-i",
                "pipe:0",
                "-an",
                "-vf",
                "scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=yuv420p",
                "-c:v",
                "libsvtav1",
                "-crf",
                &c["crf"].to_string(),
                "-preset",
                &c["preset"].to_string(),
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
                c["video"].as_str().context("output path")?,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log)?)
            .spawn()?;
        let pipe = child.stdin.take();
        Ok(Self {
            child,
            pipe,
            log,
            finished: false,
        })
    }
    fn append(&mut self, image: &Image) -> Result<()> {
        use std::io::Write;
        self.pipe
            .as_mut()
            .context("AV1 pipe closed")?
            .write_all(&image.bgra()?)
            .with_context(|| {
                format!(
                    "AV1 pipe: {}",
                    std::fs::read_to_string(&self.log).unwrap_or_default()
                )
            })
    }
    fn finish(&mut self) -> Result<()> {
        drop(self.pipe.take());
        ensure!(
            self.child.wait()?.success(),
            "AV1 encoder failed: {}",
            std::fs::read_to_string(&self.log).unwrap_or_default()
        );
        self.finished = true;
        Ok(())
    }
}
impl Drop for Av1Writer {
    fn drop(&mut self) {
        if !self.finished {
            drop(self.pipe.take());
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver},
    Arc,
};
pub struct DecodeQueue {
    receiver: Option<Receiver<Result<Option<Image>>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    pub info: Info,
    pub hardware: Arc<AtomicBool>,
    pub seconds: Arc<AtomicU64>,
}
impl DecodeQueue {
    pub fn open(path: &Path) -> Result<Self> {
        let path = path.to_path_buf();
        let (tx, rx) = mpsc::sync_channel(3);
        let (info_tx, info_rx) = mpsc::sync_channel(1);
        let hardware = Arc::new(AtomicBool::new(false));
        let seconds = Arc::new(AtomicU64::new(0));
        let (hw, secs) = (hardware.clone(), seconds.clone());
        let worker = std::thread::Builder::new()
            .name("rife.decode".into())
            .spawn(move || {
                objc2::rc::autoreleasepool(|_| {
                    let mut decoder = match Decoder::open(&path) {
                        Ok(d) => d,
                        Err(e) => {
                            let _ = info_tx.send(Err(e));
                            return;
                        }
                    };
                    if info_tx.send(Ok(decoder.info.clone())).is_err() {
                        return;
                    }
                    loop {
                        let next = objc2::rc::autoreleasepool(|_| decoder.read_frame());
                        hw.store(decoder.hardware, Ordering::Relaxed);
                        secs.store(decoder.seconds.to_bits(), Ordering::Relaxed);
                        let done = !matches!(&next, Ok(Some(_)));
                        if tx.send(next).is_err() || done {
                            break;
                        }
                    }
                });
            })?;
        let info = info_rx.recv().context("decode setup worker stopped")??;
        Ok(Self {
            receiver: Some(rx),
            worker: Some(worker),
            info,
            hardware,
            seconds,
        })
    }
    pub fn read_frame(&mut self) -> Result<Option<Image>> {
        self.receiver
            .as_ref()
            .context("decode queue closed")?
            .recv()
            .context("decode worker stopped")?
    }
}
impl Drop for DecodeQueue {
    fn drop(&mut self) {
        drop(self.receiver.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
