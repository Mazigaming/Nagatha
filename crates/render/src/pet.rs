//! One type for "whatever the skin directory holds": a sprite sheet or a 3D model.
//! A `skin.toml` with a `model = "..."` key is a 3D skin; anything else is a sprite skin.

use std::path::Path;

use crate::anim::AnimDefs;
use crate::idle::IdleEvent;
use crate::model::ModelSkin;
use crate::skin::Skin;
use crate::sprite::RenderError;

pub enum PetSkin {
    Sprite(Box<Skin>),
    Model(Box<ModelSkin>),
}

/// One rendered pet picture, premultiplied ARGB.
pub struct PetFrame {
    pub pixels: Vec<u32>,
    pub width: u32,
    pub height: u32,
}

impl PetSkin {
    pub fn load(dir: &Path) -> Result<Self, RenderError> {
        let toml_path = dir.join("skin.toml");
        let text = std::fs::read_to_string(&toml_path)
            .map_err(|e| RenderError::Io(format!("cannot read {}: {e}", toml_path.display())))?;
        let table: toml::Table = toml::from_str(&text)
            .map_err(|e| RenderError::Skin(format!("{}: {e}", toml_path.display())))?;
        if table.contains_key("model") {
            Ok(Self::Model(Box::new(ModelSkin::load(dir, &text)?)))
        } else {
            Ok(Self::Sprite(Box::new(Skin::load(dir)?)))
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Sprite(s) => &s.name,
            Self::Model(m) => &m.name,
        }
    }

    /// The skin's chat character, if it defines one.
    pub fn persona(&self) -> Option<&str> {
        match self {
            Self::Sprite(_) => None,
            Self::Model(m) => m.persona.as_deref(),
        }
    }

    pub fn anims(&self) -> &AnimDefs {
        match self {
            Self::Sprite(s) => &s.anims,
            Self::Model(m) => &m.anims,
        }
    }

    pub fn default_anim(&self) -> &str {
        match self {
            Self::Sprite(s) => &s.default_anim,
            Self::Model(m) => &m.default_anim,
        }
    }

    pub fn idle_events(&self) -> &[IdleEvent] {
        match self {
            Self::Sprite(s) => &s.idle_events,
            Self::Model(m) => &m.idle_events,
        }
    }

    /// The picture for frame `idx` (as returned by `AnimPlayer::advance`).
    pub fn frame(&mut self, idx: u32) -> Option<PetFrame> {
        match self {
            Self::Sprite(s) => {
                let f = s.sheet.frame(idx)?;
                Some(PetFrame {
                    pixels: f.to_argb_premul(s.scale),
                    width: f.width * s.scale,
                    height: f.height * s.scale,
                })
            }
            Self::Model(m) => Some(PetFrame {
                pixels: m.frame(idx)?,
                width: m.width,
                height: m.height,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_skin_loads_and_has_the_core_animations() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins");
        let mut kinds = (0, 0);
        for entry in std::fs::read_dir(&root).unwrap() {
            let dir = entry.unwrap().path();
            if !dir.join("skin.toml").exists() {
                continue;
            }
            let mut skin = PetSkin::load(&dir).unwrap_or_else(|e| panic!("{e}"));
            for required in [
                "idle",
                "blink",
                "talk",
                "sleep",
                "disappointed",
                "meltdown",
                "happy",
            ] {
                assert!(
                    skin.anims().contains(required),
                    "{}: missing animation {required}",
                    skin.name()
                );
            }
            let first = skin.anims().get(skin.default_anim()).unwrap().frames[0];
            let f = skin.frame(first).expect("default animation has a frame");
            assert_eq!(f.pixels.len(), (f.width * f.height) as usize);
            match skin {
                PetSkin::Sprite(_) => kinds.0 += 1,
                PetSkin::Model(_) => kinds.1 += 1,
            }
        }
        assert!(
            kinds.0 >= 1 && kinds.1 >= 1,
            "want a sprite and a model skin: {kinds:?}"
        );
    }
}
