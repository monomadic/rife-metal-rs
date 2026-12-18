use crate::{engine::Backend, weights::Weights};
use anyhow::{Context as _, Result};
use metal_bridge::{shape_array, Context};
use objc2::{rc::Retained, AnyThread, Message};
use objc2_foundation::{NSArray, NSData, NSDictionary};
use objc2_metal_performance_shaders::MPSDataType;
use objc2_metal_performance_shaders_graph::*;
pub type T = Retained<MPSGraphTensor>;
pub struct Builder {
    prune_final: bool,
    pad_input: bool,
    stage_output: bool,
    pub g: Retained<MPSGraph>,
}
impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}
impl Builder {
    pub fn new() -> Self {
        Self {
            g: unsafe { MPSGraph::new() },
            prune_final: false,
            pad_input: false,
            stage_output: false,
        }
    }
    pub fn input(&self, shape: &[usize]) -> T {
        unsafe {
            self.g.placeholderWithShape_dataType_name(
                Some(&shape_array(shape)),
                MPSDataType::Float16,
                None,
            )
        }
    }
    pub fn constant(&self, w: &Weights, name: &str) -> Result<T> {
        let (shape, bytes) = w.tensor(name)?;
        // Transpose weights are [ky, kx, output, input]. Each spatial tap
        // needs its own prefix, unlike the contiguous bias. The model loader
        // has validated RIFE 4.26 shapes before any graph is built.
        let compact;
        let padded;
        let (shape, bytes): (&[usize], &[u8]) = match (self.prune_final, name) {
            (_, name) if self.pad_input && name.ends_with(".conv0.0.0.weight") => {
                // HWIO: zero four input rows at each spatial tap. Stage 0 stays at 15.
                let input = 28;
                anyhow::ensure!(
                    shape.len() == 4 && shape[..3] == [3, 3, input] && shape[3] > 0,
                    "unexpected {name} shape: {shape:?}"
                );
                let depth = 32;
                let row = shape[3] * 2;
                padded = [3, 3, depth, shape[3]];
                let mut result = vec![0; 9 * depth * row];
                for (src, dst) in bytes
                    .chunks_exact(input * row)
                    .zip(result.chunks_exact_mut(depth * row))
                {
                    dst[..src.len()].copy_from_slice(src);
                }
                compact = result;
                (&padded, &compact)
            }
            (true, "block4.lastconv.0.weight") => {
                anyhow::ensure!(
                    shape == [4, 4, 52, 32],
                    "unexpected {name} shape: {shape:?}"
                );
                compact = bytes
                    .as_chunks::<{ 52 * 32 * 2 }>()
                    .0
                    .iter()
                    .flat_map(|tap| tap[..20 * 32 * 2].iter().copied())
                    .collect::<Vec<_>>();
                (&[4, 4, 20, 32], &compact)
            }
            (true, "block4.lastconv.0.bias") => {
                anyhow::ensure!(shape == [52], "unexpected {name} shape: {shape:?}");
                (&[20], &bytes[..20 * 2])
            }
            _ => (shape, bytes),
        };
        Ok(unsafe {
            self.g.constantWithData_shape_dataType(
                &NSData::with_bytes(bytes),
                &shape_array(shape),
                MPSDataType::Float16,
            )
        })
    }
    pub fn scalar(&self, v: f64) -> T {
        unsafe { self.g.constantWithScalar_dataType(v, MPSDataType::Float16) }
    }
    pub fn add(&self, a: &MPSGraphTensor, b: &MPSGraphTensor) -> T {
        unsafe {
            self.g
                .additionWithPrimaryTensor_secondaryTensor_name(a, b, None)
        }
    }
    pub fn mul(&self, a: &MPSGraphTensor, b: &MPSGraphTensor) -> T {
        unsafe {
            self.g
                .multiplicationWithPrimaryTensor_secondaryTensor_name(a, b, None)
        }
    }
    pub fn reshape(&self, x: &MPSGraphTensor, shape: &[usize]) -> T {
        unsafe {
            self.g
                .reshapeTensor_withShape_name(x, &shape_array(shape), None)
        }
    }
    pub fn shape(x: &MPSGraphTensor) -> Vec<usize> {
        unsafe { x.shape().unwrap().iter().map(|n| n.as_usize()).collect() }
    }
    pub fn cat(&self, x: &[T]) -> T {
        unsafe {
            self.g
                .concatTensors_dimension_name(&NSArray::from_retained_slice(x), 3, None)
        }
    }
    pub fn resize(&self, x: &MPSGraphTensor, scale: f64) -> T {
        let s = Self::shape(x);
        unsafe {
            self.g
                .resizeTensor_size_mode_centerResult_alignCorners_layout_name(
                    x,
                    &shape_array(&[
                        ((s[1] as f64 * scale).round()) as usize,
                        ((s[2] as f64 * scale).round()) as usize,
                    ]),
                    MPSGraphResizeMode::Bilinear,
                    true,
                    false,
                    MPSGraphTensorNamedDataLayout::NHWC,
                    None,
                )
        }
    }
    pub fn leaky(&self, x: &MPSGraphTensor) -> T {
        unsafe {
            let z = self.scalar(0.0);
            let pos = self
                .g
                .maximumWithPrimaryTensor_secondaryTensor_name(x, &z, None);
            let neg = self
                .g
                .minimumWithPrimaryTensor_secondaryTensor_name(x, &z, None);
            self.add(&pos, &self.mul(&self.scalar(0.2), &neg))
        }
    }
    pub fn conv(
        &self,
        x: &MPSGraphTensor,
        w: &Weights,
        prefix: &str,
        stride: usize,
        deconv: bool,
    ) -> Result<T> {
        unsafe {
            let weight = self.constant(w, &format!("{prefix}.weight"))?;
            let bias = self.constant(w, &format!("{prefix}.bias"))?;
            let d=MPSGraphConvolution2DOpDescriptor::descriptorWithStrideInX_strideInY_dilationRateInX_dilationRateInY_groups_paddingLeft_paddingRight_paddingTop_paddingBottom_paddingStyle_dataLayout_weightsLayout(stride,stride,1,1,1,1,1,1,1,MPSGraphPaddingStyle::Explicit,MPSGraphTensorNamedDataLayout::NHWC,MPSGraphTensorNamedDataLayout::HWIO).context("convolution descriptor")?;
            let c = if deconv {
                let xs = Self::shape(x);
                let ws = Self::shape(&weight);
                self.g.convolutionTranspose2DWithSourceTensor_weightsTensor_outputShape_descriptor_name(x,&weight,&shape_array(&[xs[0],xs[1]*stride,xs[2]*stride,ws[2]]),&d,None)
            } else {
                self.g
                    .convolution2DWithSourceTensor_weightsTensor_descriptor_name(
                        x, &weight, &d, None,
                    )
            };
            let channels = Self::shape(&bias)[0];
            Ok(self.add(&c, &self.reshape(&bias, &[1, 1, 1, channels])))
        }
    }
}
impl Builder {
    pub fn shuffle(&self, x: &MPSGraphTensor) -> T {
        let s = Self::shape(x);
        let (b, h, w, c) = (s[0], s[1], s[2], s[3] / 4);
        let x = self.reshape(x, &[b, h, w, c, 2, 2]);
        let x = unsafe {
            self.g
                .transposeTensor_permutation_name(&x, &shape_array(&[0, 1, 4, 2, 5, 3]), None)
        };
        self.reshape(&x, &[b, h * 2, w * 2, c])
    }
    pub fn slice(&self, x: &MPSGraphTensor, start: usize, len: usize) -> T {
        unsafe {
            self.g
                .sliceTensor_dimension_start_length_name(x, 3, start as isize, len as isize, None)
        }
    }
    pub fn head(&self, w: &Weights, x: &MPSGraphTensor) -> Result<T> {
        let mut x = x.retain();
        for i in 0..3 {
            x = self.leaky(
                self.conv(
                    &x,
                    w,
                    &format!("encode.cnn{i}"),
                    if i == 0 { 2 } else { 1 },
                    false,
                )?
                .as_ref(),
            );
        }
        self.conv(&x, w, "encode.cnn3", 2, true)
    }
    pub fn block(
        &self,
        w: &Weights,
        mut x: T,
        flow: Option<&MPSGraphTensor>,
        i: usize,
        scale: usize,
    ) -> Result<Vec<T>> {
        if scale != 1 {
            x = self.resize(&x, 1.0 / scale as f64);
        }
        let x = self.append_flow(x, flow, scale);
        self.block_from_input(w, x, i, scale)
    }
    fn append_flow(&self, mut x: T, flow: Option<&MPSGraphTensor>, scale: usize) -> T {
        if let Some(flow) = flow {
            let f = if scale == 1 {
                flow.retain()
            } else {
                self.mul(
                    &self.resize(flow, 1.0 / scale as f64),
                    &self.scalar(1.0 / scale as f64),
                )
            };
            x = self.cat(&[x, f]);
        }
        x
    }
    fn block_from_input(&self, w: &Weights, mut x: T, i: usize, scale: usize) -> Result<Vec<T>> {
        let p = format!("block{i}");
        for j in 0..2 {
            x = self.leaky(
                self.conv(&x, w, &format!("{p}.conv0.{j}.0"), 2, false)?
                    .as_ref(),
            );
        }
        for j in 0..8 {
            let y = self.conv(&x, w, &format!("{p}.convblock.{j}.conv"), 1, false)?;
            let beta = self.constant(w, &format!("{p}.convblock.{j}.beta"))?;
            x = self.leaky(&self.add(&self.mul(&y, &beta), &x));
        }
        let last = self.conv(&x, w, &format!("{p}.lastconv.0"), 2, true)?;
        if self.stage_output {
            return Ok(vec![last]);
        }
        let mut x = self.shuffle(&last);
        if scale != 1 {
            x = self.resize(&x, scale as f64);
        }
        let f = self.slice(&x, 0, 4);
        let f = if scale == 1 {
            f
        } else {
            self.mul(&f, &self.scalar(scale as f64))
        };
        let mask = self.slice(&x, 4, 1);
        if self.prune_final && i == 4 {
            Ok(vec![f, mask])
        } else {
            Ok(vec![f, mask, self.slice(&x, 5, 8)])
        }
    }
    pub fn compile(self, inputs: Vec<T>, outputs: Vec<T>) -> Result<Compiled> {
        unsafe {
            let types: Vec<_> = inputs
                .iter()
                .map(|x| {
                    MPSGraphShapedType::initWithShape_dataType(
                        MPSGraphShapedType::alloc(),
                        x.shape().as_deref(),
                        MPSDataType::Float16,
                    )
                })
                .collect();
            let keys: Vec<_> = inputs.iter().map(|x| &**x).collect();
            let values: Vec<_> = types.iter().map(|x| &**x).collect();
            let exe = self
                .g
                .compileWithDevice_feeds_targetTensors_targetOperations_compilationDescriptor(
                    Some(Context::shared()?.graph_device()),
                    &NSDictionary::from_slices(&keys, &values),
                    &NSArray::from_retained_slice(&outputs),
                    None,
                    None,
                );
            let order = exe
                .feedTensors()
                .context("missing feed tensors")?
                .iter()
                .map(|t| {
                    inputs
                        .iter()
                        .position(|x| std::ptr::eq(&**x, &*t))
                        .context("unknown feed")
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Compiled {
                exe,
                order,
                _graph: self.g,
            })
        }
    }
}
pub struct Compiled {
    exe: Retained<MPSGraphExecutable>,
    order: Vec<usize>,
    _graph: Retained<MPSGraph>,
}
impl Compiled {
    pub fn encode(
        &self,
        cb: &crate::gpu::Command,
        inputs: &[Retained<MPSGraphTensorData>],
        outputs: &[Retained<MPSGraphTensorData>],
    ) {
        unsafe {
            cb.end_compute();
            let feeds: Vec<_> = self.order.iter().map(|&i| inputs[i].clone()).collect();
            self.exe
                .encodeToCommandBuffer_inputsArray_resultsArray_executionDescriptor(
                    &cb.cb,
                    &NSArray::from_retained_slice(&feeds),
                    Some(&NSArray::from_retained_slice(outputs)),
                    None,
                );
        }
    }
}
pub fn head(w: &Weights, iw: usize, ih: usize) -> Result<Compiled> {
    let g = Builder::new();
    let x = g.input(&[1, ih, iw, 3]);
    let y = g.head(w, &x)?;
    g.compile(vec![x], vec![y])
}
pub fn stage(w: &Weights, iw: usize, ih: usize, i: usize, scale: usize) -> Result<Compiled> {
    build_stage(w, iw, ih, i, scale, Backend::Graph)
}
pub(crate) fn build_stage(
    w: &Weights,
    iw: usize,
    ih: usize,
    i: usize,
    scale: usize,
    backend: Backend,
) -> Result<Compiled> {
    let mut g = Builder::new();
    g.stage_output = backend.stage_output();
    g.prune_final = backend.prunes() && i == 4;
    let depth = if i == 4 {
        backend.gather()
    } else {
        backend.early(i)
    };
    let (inputs, x) = if let Some(c) = depth {
        g.pad_input = c == 32;
        let x = g.input(&[1, ih / scale, iw / scale, c]);
        (vec![x.clone()], x)
    } else {
        stage_input(
            &g,
            iw,
            ih,
            i,
            scale,
            backend.resizes_first(),
            backend.warp_scale(i),
        )
    };
    let outputs = g.block_from_input(w, x, i, scale)?;
    g.compile(inputs, outputs)
}

fn stage_input(
    g: &Builder,
    iw: usize,
    ih: usize,
    i: usize,
    scale: usize,
    resize_first: bool,
    warp_scale: usize,
) -> (Vec<T>, T) {
    // Spatial interpolation is channel-independent. Flow is always resized
    // separately because its displacement also changes with the scale.
    let join = |sources: &[T]| {
        if scale == 1 {
            return g.cat(sources);
        }
        let factor = 1.0 / scale as f64;
        if resize_first {
            let small: Vec<_> = sources
                .iter()
                .map(|source| g.resize(source, factor))
                .collect();
            g.cat(&small)
        } else {
            g.resize(&g.cat(sources), factor)
        }
    };
    let image = || g.input(&[1, ih, iw, 3]);
    let feature = || g.input(&[1, ih, iw, 4]);
    let mask = || g.input(&[1, ih, iw, 1]);
    let (a, b, t) = (image(), image(), mask());
    let (inputs, x, flow) = if i == 0 {
        let (f0, f1) = (feature(), feature());
        let x = join(&[a.clone(), b.clone(), f0.clone(), f1.clone(), t.clone()]);
        (vec![a, b, f0, f1, t], x, None)
    } else {
        let warped = |c| g.input(&[1, ih / warp_scale, iw / warp_scale, c]);
        let (w0, w1, f0, f1, m, f, flow) = (
            warped(3),
            warped(3),
            warped(4),
            warped(4),
            mask(),
            g.input(&[1, ih, iw, 8]),
            feature(),
        );
        let x = if warp_scale > 1 {
            let factor = 1.0 / scale as f64;
            g.cat(&[
                w0.clone(),
                w1.clone(),
                f0.clone(),
                f1.clone(),
                g.resize(&t, factor),
                g.resize(&m, factor),
                g.resize(&f, factor),
            ])
        } else {
            join(&[
                w0.clone(),
                w1.clone(),
                f0.clone(),
                f1.clone(),
                t.clone(),
                m.clone(),
                f.clone(),
            ])
        };
        (
            vec![a, b, t, w0, w1, f0, f1, m, f, flow.clone()],
            x,
            Some(flow),
        )
    };
    (inputs, g.append_flow(x, flow.as_deref(), scale))
}
#[cfg(test)]
pub(crate) fn early_reference(
    iw: usize,
    ih: usize,
    i: usize,
    backend: Backend,
) -> Result<Compiled> {
    let g = Builder::new();
    let (inputs, x) = stage_input(
        &g,
        iw,
        ih,
        i,
        16 >> i,
        backend.resizes_first(),
        backend.warp_scale(i),
    );
    g.compile(inputs, vec![x])
}
#[cfg(test)]
pub(crate) fn gather_reference(iw: usize, ih: usize) -> Result<Compiled> {
    let g = Builder::new();
    let (inputs, x) = stage_input(&g, iw, ih, 4, 1, false, 1);
    g.compile(inputs, vec![x])
}
// Separate diagnostic executable. Exposing the intermediate may change
// compilation, so the production executables are also tested end to end.
#[cfg(test)]
pub(crate) fn resize_probe(
    w: &Weights,
    iw: usize,
    ih: usize,
    i: usize,
    resize_first: bool,
) -> Result<Compiled> {
    let g = Builder::new();
    let scale = w.header.scale_list[i];
    let (inputs, x) = stage_input(&g, iw, ih, i, scale, resize_first, 1);
    let mut outputs = g.block_from_input(w, x.clone(), i, scale)?;
    outputs.push(x);
    g.compile(inputs, outputs)
}
pub fn addition(iw: usize, ih: usize, c: usize) -> Result<Compiled> {
    let g = Builder::new();
    let a = g.input(&[1, ih, iw, c]);
    let b = g.input(&[1, ih, iw, c]);
    let out = g.add(&a, &b);
    g.compile(vec![a, b], vec![out])
}
