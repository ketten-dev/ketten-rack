pub use ketten_dsp::{
    convolver, doom, effects, hardkick, piano, sampler, sf2, shaper, versatile,
};
pub mod mic;

use std::path::PathBuf;

/// Returns the KettenRack assets directory next to the deployed VST3:
/// `C:\Users\Rien\AppData\Local\Programs\Common\VST3\ketten-rack\assets`
/// Falls back to a local `./assets` directory if `LOCALAPPDATA` is unavailable.
pub fn assets_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local)
            .join("Programs")
            .join("Common")
            .join("VST3")
            .join("ketten-rack")
            .join("assets");
        return p;
    }
    PathBuf::from("assets")
}

pub fn irs_dir() -> PathBuf {
    assets_dir().join("irs")
}

pub fn soundfonts_dir() -> PathBuf {
    assets_dir().join("soundfonts")
}

pub fn profiles_dir() -> PathBuf {
    assets_dir().join("profiles")
}

pub fn samples_dir() -> PathBuf {
    assets_dir().join("samples")
}
