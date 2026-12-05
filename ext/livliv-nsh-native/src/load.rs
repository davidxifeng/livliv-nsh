//! Loading a model: `model.json`, keyforms, and the images its layers name, from a folder on disk
//! or from an in-memory package (`zip.rs`).

use std::{collections::HashMap, path::Path, sync::Arc};

use crate::{
    model::{ModelDef, read_model},
    pixels::{Pixels, decode, decode_straight},
};

/// Where a model's files come from during loading: its folder on disk, or a package's files by path.
enum Source {
    /// The model's folder (`loadDir`).
    Dir(std::path::PathBuf),
    /// A package's files (`loadZip`, `loadFiles`), by their path in the package.
    Files(HashMap<String, Vec<u8>>),
}

impl Source {
    /// The file at `path` (a package's path, `/` separated), if it has one.
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let norm = path.replace('\\', "/");
        if crate::zip::leaves_package(&norm) {
            return None;
        }
        match self {
            Source::Dir(dir) => {
                let candidate = dir.join(&norm);
                // Ensure symlinks or path segments cannot escape the model directory.
                if let (Ok(real_dir), Ok(real_file)) =
                    (std::fs::canonicalize(dir), std::fs::canonicalize(&candidate))
                {
                    if !real_file.starts_with(&real_dir) {
                        return None;
                    }
                    return std::fs::read(real_file).ok();
                }
                None
            }
            Source::Files(files) => files.get(&norm).cloned(),
        }
    }
}

/// A model ready to draw: what `model.json` says, optional keyforms, and every image a layer shows.
pub struct Model {
    pub def: ModelDef,
    /// Optional head-turn keyforms file loaded alongside `model.json`.
    pub keyforms: Option<crate::keyforms::KeyformFile>,
    /// The layers' images, as `def.layers` lists them.
    pub layers: Vec<LayerImages>,
    /// What a view fits of it (`fit`): 0 the head-chest frame, 1 the whole canvas, 2 down to the knees.
    pub fit: std::sync::atomic::AtomicU8,
}

/// A layer's images, each the size of the layer's box.
pub struct LayerImages {
    pub tex: Pixels,
    /// A mouth's shapes, closed first.
    pub frames: Vec<Pixels>,
    /// An eye's whites.
    pub mask: Option<Pixels>,
    /// An expression drawn without its own mouth while the character talks.
    pub talk: Option<Pixels>,
    /// A lid's image as it was drawn, for the closed lash line (`decode_straight`).
    pub full: Option<Pixels>,
}

impl Model {
    /// The box of the drawing a view shows at rest, in model pixels: a
    /// full-body model's `frame`, else the whole drawing.
    pub fn fit_box(&self) -> [f64; 4] {
        let canvas = [self.def.canvas[0], self.def.canvas[1]];
        let fb = crate::fullbody::full_body(&self.def.anchors, canvas);
        let fit = match self.fit.load(std::sync::atomic::Ordering::Relaxed) {
            1 => crate::fullbody::Fit::Whole,
            2 => crate::fullbody::Fit::Knee,
            _ => crate::fullbody::Fit::Frame,
        };
        crate::fullbody::fit_box(fit, &self.def.anchors, canvas, fb).unwrap_or([0.0, 0.0, canvas[0], canvas[1]])
    }
}

/// Loads the model whose folder is `dir`: reads `model.json` and every image
/// its layers name, each the size the layer says.
pub fn load_dir(dir: &Path) -> Result<Arc<Model>, String> {
    load(Source::Dir(dir.to_path_buf()))
}

/// Loads a model from a package's files (`loadFiles`), by their path in the package.
/// Locates `model.json` at the root or inside a nested folder using `zip::package_model_json`.
pub fn load_files(files: HashMap<String, Vec<u8>>) -> Result<Arc<Model>, String> {
    let prefix = crate::zip::package_model_json(files.keys().map(String::as_str))
        .map(|p| p.strip_suffix("model.json").unwrap_or("").to_string())
        .unwrap_or_default();
    let files = if prefix.is_empty() {
        files
    } else {
        files
            .into_iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|rel| (rel.to_string(), v)))
            .collect()
    };
    load(Source::Files(files))
}

/// Loads a model from a `.livliv` package (`loadZip`).
pub fn load_zip(zip: &[u8]) -> Result<Arc<Model>, String> {
    load_files(crate::zip::unzip(zip)?)
}

/// Every image a layer names, each the size the layer says, from `src`.
fn load(src: Source) -> Result<Arc<Model>, String> {
    let json = src.read("model.json").ok_or_else(|| "model.json is missing".to_string())?;
    let def = read_model(&json)?;
    let layers = def
        .layers
        .iter()
        .map(|layer| {
            let (w, h) = (layer.w as u32, layer.h as u32);
            Ok(LayerImages {
                tex: image_at(&src, &layer.texture, &layer.id, w, h)?,
                frames: layer
                    .frames
                    .iter()
                    .map(|path| image_at(&src, path, &layer.id, w, h))
                    .collect::<Result<_, _>>()?,
                mask: layer
                    .mask
                    .as_ref()
                    .map(|path| image_at(&src, path, &layer.id, w, h))
                    .transpose()?,
                talk: layer
                    .talk
                    .as_ref()
                    .map(|path| image_at(&src, path, &layer.id, w, h))
                    .transpose()?,
                full: if layer.role.as_deref().is_some_and(|r| r.starts_with("lid_")) {
                    let bytes = src
                        .read(&layer.texture)
                        .ok_or_else(|| format!("layer `{}`: {} is missing", layer.id, layer.texture))?;
                    Some(decode_straight(bytes).map_err(|e| format!("layer `{}`: {e}", layer.id))?)
                } else {
                    None
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let keyforms = def
        .keyforms
        .as_deref()
        .and_then(|name| src.read(name))
        .and_then(|bytes| crate::keyforms::read(&String::from_utf8_lossy(&bytes)));
    Ok(Arc::new(Model { def, keyforms, layers, fit: std::sync::atomic::AtomicU8::new(0) }))
}

/// The image at `path`, as the layer `id` says it is: `w` × `h`.
fn image_at(src: &Source, path: &str, id: &str, w: u32, h: u32) -> Result<Pixels, String> {
    let bytes = src
        .read(path)
        .ok_or_else(|| format!("layer `{id}`: {path} is missing"))?;
    let pixels = decode(bytes).map_err(|e| format!("layer `{id}`: {path}: {e}"))?;
    if (pixels.width, pixels.height) != (w, h) {
        return Err(format!(
            "layer `{id}`: {path} is {} × {}, the layer says {w} × {h}",
            pixels.width, pixels.height
        ));
    }
    Ok(pixels)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Shared minimal inline `ModelDef` fixture for unit tests across 2.5D modules.
    pub(crate) fn test_model_def(name: &str, canvas: f64) -> ModelDef {
        let half = canvas / 2.0;
        let q = canvas / 4.0;
        let json = format!(
            r#"{{"format":"livliv-model","version":4,"name":"{name}","canvas":[{canvas},{canvas}],
                "anchors":{{"head":{{"cx":{half},"cy":{half},"rx":{q},"ry":{q}}},
                "face":[{f0},{f0},{f1},{f1}],
                "neck_y":{ny},"bottom_y":{by},"hair_root_y":{hy}}},
                "layers":[{{"id":"face","texture":"textures/face.webp","x":0,"y":0,"w":{canvas},"h":{canvas},"group":"head"}}]}}"#,
            f0 = canvas * 0.125,
            f1 = canvas * 0.875,
            ny = canvas * 0.625,
            by = canvas * 0.9375,
            hy = canvas * 0.1875,
        );
        crate::model::read_model(json.as_bytes()).expect("valid test model")
    }

    /// Shared minimal inline `Model` fixture with optional layer images.
    pub(crate) fn test_model(name: &str, canvas: f64, layers: Vec<LayerImages>) -> Arc<Model> {
        Arc::new(Model {
            def: test_model_def(name, canvas),
            keyforms: None,
            layers,
            fit: std::sync::atomic::AtomicU8::new(0),
        })
    }

    #[test]
    fn bundled_kujira_zip_loads_with_expected_layers_and_parts() {
        let zip_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/p01.livliv");
        let bytes = std::fs::read(&zip_path).expect("assets/p01.livliv");
        let model = load_zip(&bytes).expect("Kujira package");
        assert_eq!(model.def.name, "Kujira");
        assert_eq!(model.layers.len(), 42);
        assert_eq!(
            model.def.rig.as_ref().and_then(|r| r.parts.as_ref()).map_or(0, Vec::len),
            2
        );
        assert_eq!(model.fit_box(), [0.0, 0.0, 1024.0, 1536.0]);
    }

    #[test]
    fn missing_dir_reports_missing_manifest() {
        let missing = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/nonexistent_dir");
        let err = match load_dir(&missing) {
            Ok(_) => panic!("expected missing dir error"),
            Err(e) => e,
        };
        assert!(err.contains("model.json"), "unexpected error: {err}");
    }

    #[test]
    fn load_zip_supports_top_level_folder() {
        use image::ImageEncoder;
        let mut png = Vec::new();
        let px = vec![255u8; 4 * 4 * 4];
        image::codecs::png::PngEncoder::new(&mut std::io::Cursor::new(&mut png))
            .write_image(&px, 4, 4, image::ExtendedColorType::Rgba8)
            .expect("png");
        let manifest = br#"{"format":"livliv-model","version":4,"name":"Nested","canvas":[16,16],
            "anchors":{"head":{"cx":8,"cy":8,"rx":4,"ry":4},"face":[2,2,14,14],
            "neck_y":10,"top_y":1,"bottom_y":15,"hair_root_y":3},
            "layers":[{"id":"face","texture":"textures/face.png","x":0,"y":0,"w":4,"h":4,"group":"head"}]}"#;
        let zip = crate::zip::tests::zip_of(&[
            ("nested_pkg/model.json", manifest),
            ("nested_pkg/textures/face.png", &png),
        ]);
        let model = load_zip(&zip).expect("nested zip loads");
        assert_eq!(model.def.name, "Nested");
        assert_eq!(model.layers.len(), 1);
    }
}