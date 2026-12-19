//! Pinned ImageSR bundle. Expose a single ID, never accept file paths from the UI.
use super::models::{Kind, Model};

pub const ID: &str = "kandinsky_imagesr_2";
pub const NAME: &str = "Kandinsky ImageSR 2.0";
pub const DIR: &str = "Kandinsky-ImageSR-2.0";
macro_rules! revision {
    () => {
        "44f95143faaac940723baba66e82ad01e8f0cba7"
    };
}
macro_rules! part {
    ($file:literal, $size:literal, $hash:literal) => {
        Model {
            id: ID,
            name: NAME,
            usage: &["upscale", "image"],
            license: "MIT · VAE Apache-2.0",
            kind: Kind::Upscale,
            file: $file,
            bytes: $size,
            sha256: Some($hash),
            revision: revision!(),
            url: concat!(
                "https://huggingface.co/kandinskylab/Kandinsky-ImageSR-2.0/resolve/",
                revision!(),
                "/",
                $file
            ),
        }
    };
}
pub const FILES: &[Model] = &[
    part!(
        "model_index.json",
        477,
        "30b0f0c5820935680b243b3b1e388cc57db06f2cfa2d41f091ebcb99b29bbab7"
    ),
    part!(
        "transformer/config.json",
        737,
        "6ea93df1a9e2279ca858862bbe1b03b1c3fa4568c1c26961022005b0b550bf9f"
    ),
    part!(
        "vae/config.json",
        824,
        "d37d708148a6d63f00080f2e9ab67904de8a52cb75b2601b1ca9dbd3674850a1"
    ),
    part!(
        "vae/diffusion_pytorch_model.safetensors",
        167666902,
        "f5b59a26851551b67ae1fe58d32e76486e1e812def4696a4bea97f16604d40a3"
    ),
    part!(
        "transformer/diffusion_pytorch_model.safetensors",
        7929931224,
        "ec04f8d456b197bb0281d0ea7bb263f096d4ba3899233fa5c2ff8aceea8796af"
    ),
];
