use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{collections::HashMap, path::Path};
#[derive(Deserialize)]
pub struct Entry {
    pub name: String,
    pub dtype: String,
    pub shape: Vec<usize>,
    pub offset: usize,
    pub size: usize,
}
#[derive(Deserialize)]
pub struct Header {
    pub model: String,
    pub scale_list: Vec<usize>,
    pub ifblock_channels: Vec<usize>,
    pub tensors: Vec<Entry>,
}
pub struct Weights {
    pub header: Header,
    bytes: Vec<u8>,
    blob: usize,
    index: HashMap<String, usize>,
}
impl Weights {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            std::fs::metadata(path)?.len() <= 512 * 1024 * 1024,
            "model exceeds 512 MiB limit"
        );
        let bytes =
            std::fs::read(path).with_context(|| format!("read model {}", path.display()))?;
        ensure!(
            bytes.len() >= 12 && &bytes[..4] == b"RMW1",
            "invalid RMW magic"
        );
        ensure!(
            u32::from_le_bytes(bytes[4..8].try_into()?) == 1,
            "unsupported RMW version"
        );
        let len = u32::from_le_bytes(bytes[8..12].try_into()?) as usize;
        let end = 12usize.checked_add(len).context("header overflow")?;
        ensure!(end <= bytes.len(), "truncated header");
        let header: Header = serde_json::from_slice(&bytes[12..end])?;
        ensure!(
            header.scale_list == [16, 8, 4, 2, 1],
            "requires RIFE 4.26 scale list"
        );
        ensure!(
            header.model == "rife-v4.26"
                && header.ifblock_channels == [192, 128, 96, 64, 32]
                && header.tensors.len() == 158,
            "requires RIFE 4.26 architecture"
        );
        let blob = end.checked_add(15).context("alignment overflow")? & !15;
        let mut index = HashMap::new();
        for (i, e) in header.tensors.iter().enumerate() {
            ensure!(
                e.dtype == "f16" || e.dtype == "float16" || e.dtype == "fp16",
                "unsupported weight dtype {}",
                e.dtype
            );
            let count = e
                .shape
                .iter()
                .try_fold(1usize, |n, &d| if d == 0 { None } else { n.checked_mul(d) })
                .context("invalid tensor shape")?;
            ensure!(
                count.checked_mul(2) == Some(e.size),
                "tensor byte count mismatch: {}",
                e.name
            );
            ensure!(
                blob.checked_add(e.offset)
                    .and_then(|s| s.checked_add(e.size))
                    .is_some_and(|n| n <= bytes.len()),
                "tensor outside model: {}",
                e.name
            );
            ensure!(
                index.insert(e.name.clone(), i).is_none(),
                "duplicate tensor"
            );
        }
        let result = Self {
            header,
            bytes,
            blob,
            index,
        };
        result.validate_architecture()?;
        Ok(result)
    }
    fn validate_architecture(&self) -> Result<()> {
        let check = |name: String, expected: &[usize]| -> Result<()> {
            let (shape, _) = self.tensor(&name)?;
            ensure!(
                shape == expected,
                "wrong shape for {name}: {shape:?}, expected {expected:?}"
            );
            Ok(())
        };
        for i in 0..4 {
            let (k, input, output) = if i == 0 {
                (3, 3, 16)
            } else if i == 3 {
                (4, 4, 16)
            } else {
                (3, 16, 16)
            };
            check(format!("encode.cnn{i}.weight"), &[k, k, input, output])?;
            check(
                format!("encode.cnn{i}.bias"),
                &[if i == 3 { 4 } else { 16 }],
            )?;
        }
        for (i, &c) in self.header.ifblock_channels.iter().enumerate() {
            let p = format!("block{i}");
            check(
                format!("{p}.conv0.0.0.weight"),
                &[3, 3, if i == 0 { 15 } else { 28 }, c / 2],
            )?;
            check(format!("{p}.conv0.0.0.bias"), &[c / 2])?;
            check(format!("{p}.conv0.1.0.weight"), &[3, 3, c / 2, c])?;
            check(format!("{p}.conv0.1.0.bias"), &[c])?;
            for j in 0..8 {
                check(format!("{p}.convblock.{j}.conv.weight"), &[3, 3, c, c])?;
                check(format!("{p}.convblock.{j}.conv.bias"), &[c])?;
                check(format!("{p}.convblock.{j}.beta"), &[1, 1, 1, c])?;
            }
            check(format!("{p}.lastconv.0.weight"), &[4, 4, 52, c])?;
            check(format!("{p}.lastconv.0.bias"), &[52])?;
        }
        Ok(())
    }
    pub fn tensor(&self, name: &str) -> Result<(&[usize], &[u8])> {
        let e = &self.header.tensors[*self
            .index
            .get(name)
            .with_context(|| format!("missing weight {name}"))?];
        Ok((
            &e.shape,
            &self.bytes[self.blob + e.offset..self.blob + e.offset + e.size],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[test]
    fn malformed_ranges_and_graph_shapes_fail_before_gpu_execution() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rife-weight-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("bad.rmw");
        std::fs::write(&path, b"bad").unwrap();
        assert!(Weights::load(&path).is_err());
        let valid = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../native/.build-deps/rife-metal/Sources/RifeMetal/Resources/rife-v4.26.rmw");
        let bytes = std::fs::read(&valid).expect("run ./prepare.sh before tests");
        let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let blob = (12 + len + 15) & !15;
        let original: serde_json::Value = serde_json::from_slice(&bytes[12..12 + len]).unwrap();
        for kind in 0..3 {
            let mut header = original.clone();
            match kind {
                0 => header["tensors"][0]["offset"] = serde_json::json!(usize::MAX),
                1 => {
                    header["tensors"][0]["shape"] = serde_json::json!([1, 9, 3, 16]);
                }
                _ => {
                    header["tensors"][1]["name"] = header["tensors"][0]["name"].clone();
                }
            }
            let header = serde_json::to_vec(&header).unwrap();
            let mut out = b"RMW1".to_vec();
            out.extend(1u32.to_le_bytes());
            out.extend((header.len() as u32).to_le_bytes());
            out.extend(header);
            out.resize((out.len() + 15) & !15, 0);
            out.extend(&bytes[blob..]);
            std::fs::write(&path, &out).unwrap();
            assert!(Weights::load(&path).is_err());
        }
    }
}
