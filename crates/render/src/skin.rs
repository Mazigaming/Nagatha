use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::anim::AnimDefs;
use crate::sprite::{RenderError, SpriteSheet};

#[derive(Debug, Clone, Deserialize)]
pub struct SkinConfig {
    pub name: String,
    pub author: String,
    pub scale: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub sheet: String,
    pub default_anim: String,
    #[serde(default)]
    pub animations: HashMap<String, SkinAnim>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SkinAnim {
    pub frames: Vec<u32>,
    pub fps: f64,
    pub looping: bool,
}

#[derive(Debug, Clone)]
pub struct Skin {
    pub name: String,
    pub author: String,
    pub scale: u32,
    pub sheet: SpriteSheet,
    pub anims: AnimDefs,
    pub default_anim: String,
}

impl Skin {
    pub fn load(dir: &Path) -> Result<Self, RenderError> {
        let toml_path = dir.join("skin.toml");
        let bytes = std::fs::read(&toml_path).map_err(|e| RenderError::Io(e.to_string()))?;
        let cfg: SkinConfig = toml::from_str(&String::from_utf8_lossy(&bytes))
            .map_err(|e| RenderError::Io(e.to_string()))?;

        let sheet_path = dir.join(cfg.sheet.clone());
        let mut sheet = SpriteSheet::load(&sheet_path)?;
        sheet.frame_w = cfg.frame_width;
        sheet.frame_h = cfg.frame_height;
        sheet.cols = sheet.width / cfg.frame_width.max(1);
        sheet.rows = sheet.height / cfg.frame_height.max(1);
        let mut anims = AnimDefs::new();
        for (name, anim) in cfg.animations {
            anims.add(
                name,
                crate::anim::AnimDef::new(anim.frames, anim.fps, anim.looping),
            );
        }
        Ok(Self {
            name: cfg.name,
            author: cfg.author,
            scale: cfg.scale,
            sheet,
            anims,
            default_anim: cfg.default_anim,
        })
    }
}
