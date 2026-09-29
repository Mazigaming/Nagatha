use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct AnimDef {
    pub frames: Vec<u32>,
    pub fps: f64,
    pub looping: bool,
}

impl AnimDef {
    pub fn new(frames: Vec<u32>, fps: f64, looping: bool) -> Self {
        Self {
            frames,
            fps,
            looping,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnimDefs {
    pub defs: HashMap<String, AnimDef>,
}

impl AnimDefs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: impl Into<String>, def: AnimDef) {
        self.defs.insert(name.into(), def);
    }

    pub fn get(&self, name: &str) -> Option<&AnimDef> {
        self.defs.get(name)
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnimPlayer {
    pub anim: String,
    pub frame_index: usize,
    pub next_tick: f64,
    pub looping: bool,
    pub finished: bool,
}

impl AnimPlayer {
    pub fn new(anim: impl Into<String>, looping: bool) -> Self {
        Self {
            anim: anim.into(),
            frame_index: 0,
            next_tick: 0.0,
            looping,
            finished: false,
        }
    }

    pub fn play(&mut self, anim: impl Into<String>, looping: bool, now: f64) {
        let new_anim = anim.into();
        if self.anim != new_anim {
            self.anim = new_anim;
            self.frame_index = 0;
            self.next_tick = now;
            self.looping = looping;
            self.finished = false;
        }
    }

    pub fn advance(&mut self, now: f64, defs: &AnimDefs) -> Option<u32> {
        if self.finished {
            return None;
        }
        let def = defs.get(&self.anim)?;
        if def.frames.is_empty() {
            return None;
        }
        if now >= self.next_tick {
            let frame = def.frames[self.frame_index];
            self.frame_index += 1;
            let interval = 1.0 / def.fps.max(0.001);
            self.next_tick += interval;
            if self.frame_index >= def.frames.len() {
                if def.looping {
                    self.frame_index = 0;
                } else {
                    self.frame_index = def.frames.len() - 1;
                    self.finished = true;
                }
            }
            Some(frame)
        } else {
            Some(def.frames[self.frame_index])
        }
    }
}
