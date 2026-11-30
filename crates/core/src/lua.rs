use crate::action::{Action, Spot, Tint};
use crate::context::Context;
use crate::event::Event;
use mlua::{Function, Lua, Table, Value};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LuaError {
    #[error("lua runtime error: {0}")]
    Runtime(String),
    #[error("coach load error: {0}")]
    CoachLoad(String),
    #[error("sandbox violation: {0}")]
    Sandbox(String),
}

impl From<mlua::Error> for LuaError {
    fn from(e: mlua::Error) -> Self {
        Self::Runtime(e.to_string())
    }
}

impl From<LuaError> for mlua::Error {
    fn from(e: LuaError) -> Self {
        Self::runtime(e.to_string())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CoachStateExtra(serde_json::Value);

impl From<serde_json::Value> for CoachStateExtra {
    fn from(v: serde_json::Value) -> Self {
        Self(v)
    }
}

impl From<CoachStateExtra> for serde_json::Value {
    fn from(c: CoachStateExtra) -> Self {
        c.0
    }
}

pub struct LuaApi<'a> {
    pub ctx: &'a mut Context,
    pub outputs: &'a mut Vec<Action>,
    pub lines: &'a LineStore,
}

impl<'a> LuaApi<'a> {
    pub fn say(&mut self, coach: &str, level: u8, vars: serde_json::Value) -> Result<(), LuaError> {
        let text = self.lines.pick_line(coach, level, &vars)?;
        self.outputs.push(Action::Say(Box::new(crate::action::Say {
            text,
            level,
            buttons: vec![],
            coach: coach.to_string(),
        })));
        Ok(())
    }

    pub fn praise(&mut self, key: &str, vars: serde_json::Value) -> Result<(), LuaError> {
        let text = self.lines.pick_praise(key, &vars)?;
        self.outputs.push(Action::Say(Box::new(crate::action::Say {
            text,
            level: 0,
            buttons: vec![],
            coach: String::new(),
        })));
        Ok(())
    }

    pub fn anim(&mut self, name: &str) {
        self.outputs.push(Action::Anim(name.to_string()));
    }

    pub fn r#move(&mut self, spot: &str) {
        let s = match spot {
            "corner" => Spot::Corner,
            "center" => Spot::Center,
            _ => return,
        };
        self.outputs.push(Action::MoveTo(s));
    }

    pub fn tint(&mut self, kelvin: Option<u32>) {
        self.outputs.push(Action::Tint(Tint { kelvin }));
    }

    pub fn cooldown(&self, _key: &str, _secs: u64) -> bool {
        true
    }

    pub fn level_for(&self, secs: u64) -> u8 {
        crate::escalation::compute_level(secs, &Default::default(), self.ctx)
    }

    pub fn now(&self) -> f64 {
        self.ctx.last_event_ts
    }

    pub fn clock_hour(&self) -> u32 {
        time::OffsetDateTime::from_unix_timestamp(self.ctx.last_event_ts as i64)
            .map(|dt| dt.hour() as u32)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct LineStore {
    pub distraction: LinePool,
    pub initiation: LinePool,
    pub time: LinePool,
    pub body: LinePool,
    pub praise: std::collections::HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct LinePool {
    pub levels: [Vec<String>; 5],
}

impl LineStore {
    pub fn pick_line(
        &self,
        coach: &str,
        level: u8,
        _vars: &serde_json::Value,
    ) -> Result<String, LuaError> {
        let pool = match coach {
            "distraction" => &self.distraction,
            "initiation" => &self.initiation,
            "time" => &self.time,
            "body" => &self.body,
            _ => return Err(LuaError::CoachLoad(format!("unknown coach: {}", coach))),
        };
        let idx = level as usize;
        if idx >= pool.levels.len() || pool.levels[idx].is_empty() {
            return Err(LuaError::CoachLoad(format!(
                "no lines for {} level {}",
                coach, level
            )));
        }
        Ok(pool.levels[idx][0].clone())
    }

    /// A line for `coach` at `level`, rotating through the pool by `n`; falls back to
    /// the nearest lower level that has lines.
    pub fn pick(&self, coach: &str, level: u8, n: usize) -> Option<String> {
        let pool = match coach {
            "distraction" => &self.distraction,
            "initiation" => &self.initiation,
            "time" => &self.time,
            "body" => &self.body,
            _ => return None,
        };
        (1..=(level as usize).min(pool.levels.len() - 1))
            .rev()
            .map(|l| &pool.levels[l])
            .find(|v| !v.is_empty())
            .map(|v| v[n % v.len()].clone())
    }

    /// Load `lines/<coach>.toml` files: `level1..level4` arrays and a `[praise]` table.
    pub fn load(dir: &std::path::Path) -> Self {
        let mut store = LineStore {
            distraction: LinePool::default(),
            initiation: LinePool::default(),
            time: LinePool::default(),
            body: LinePool::default(),
            praise: std::collections::HashMap::new(),
        };
        for coach in ["distraction", "initiation", "time", "body"] {
            let Ok(text) = std::fs::read_to_string(dir.join(format!("{coach}.toml"))) else {
                continue;
            };
            let Ok(table) = toml::from_str::<toml::Table>(&text) else {
                eprintln!("nagatha: lines/{coach}.toml does not parse; skipping it");
                continue;
            };
            let strings = |v: &toml::Value| -> Vec<String> {
                v.as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let pool = match coach {
                "distraction" => &mut store.distraction,
                "initiation" => &mut store.initiation,
                "time" => &mut store.time,
                _ => &mut store.body,
            };
            for level in 1..=4 {
                if let Some(v) = table.get(&format!("level{level}")) {
                    pool.levels[level] = strings(v);
                }
            }
            if let Some(p) = table.get("praise").and_then(|p| p.as_table()) {
                for (k, v) in p {
                    store.praise.insert(k.clone(), strings(v));
                }
            }
        }
        store
    }

    pub fn pick_praise(&self, key: &str, _vars: &serde_json::Value) -> Result<String, LuaError> {
        let lines = self
            .praise
            .get(key)
            .ok_or_else(|| LuaError::CoachLoad(format!("no praise: {}", key)))?;
        Ok(lines[0].clone())
    }
}

/// Replace `{name}` placeholders; unknown ones are left as they are.
pub fn fill_vars(line: &str, vars: &std::collections::HashMap<String, String>) -> String {
    let mut out = line.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

#[derive(Debug, Clone)]
pub struct CoachModule {
    pub name: String,
    pub priority: u8,
    pub on_tick: Option<Function>,
    pub on_event: Option<Function>,
}

pub fn load_coaches(lua: &Lua, dir: &std::path::Path) -> Result<Vec<CoachModule>, LuaError> {
    let mut modules = Vec::new();

    if !dir.exists() {
        return Ok(modules);
    }

    for entry in std::fs::read_dir(dir).map_err(|e| LuaError::CoachLoad(e.to_string()))? {
        let entry = entry.map_err(|e| LuaError::CoachLoad(e.to_string()))?;
        let path = entry.path();
        if path.extension().map(|e| e == "lua").unwrap_or(false) {
            let script =
                std::fs::read_to_string(&path).map_err(|e| LuaError::CoachLoad(e.to_string()))?;

            let table: Table = lua
                .load(&script)
                .eval()
                .map_err(|e| LuaError::CoachLoad(e.to_string()))?;

            let name: String = table
                .get("name")
                .unwrap_or_else(|_| path.file_stem().unwrap().to_str().unwrap().to_string());
            let priority: u8 = table.get("priority").unwrap_or(0);
            let on_tick: Option<Function> = table.get("on_tick").ok();
            let on_event: Option<Function> = table.get("on_event").ok();

            modules.push(CoachModule {
                name,
                priority,
                on_tick,
                on_event,
            });
        }
    }

    modules.sort_by_key(|m| std::cmp::Reverse(m.priority));
    Ok(modules)
}

pub fn run_coaches(
    lua: &Lua,
    ctx: &mut Context,
    coaches: &[CoachModule],
    lines: &LineStore,
    _ev: &Event,
) -> Result<Vec<Action>, LuaError> {
    if ctx.paused || ctx.fullscreen || ctx.idle_secs > 0 {
        return Ok(Vec::new());
    }

    let ctx_table = build_ctx_table(lua, ctx)?;

    let coach_actions = {
        let mut new_actions = Vec::new();
        let outputs_ptr = &mut new_actions as *mut Vec<Action>;
        let lines_ptr = lines as *const LineStore;
        let ctx_ptr = ctx as *const Context;

        let api_table = lua.create_table()?;

        api_table.set(
            "say",
            lua.create_function(move |_, (coach, level, vars): (String, u8, Value)| unsafe {
                // A missing line is not an error: the app can still voice the coach.
                let mut map = std::collections::HashMap::new();
                if let Value::Table(t) = vars {
                    for (k, v) in t.pairs::<String, Value>().flatten() {
                        let v = match v {
                            Value::String(s) => s.to_string_lossy().to_string(),
                            Value::Integer(i) => i.to_string(),
                            Value::Number(n) => format!("{n:.0}"),
                            _ => continue,
                        };
                        map.insert(k, v);
                    }
                }
                let ctx = &*ctx_ptr;
                map.entry("mins".into())
                    .or_insert_with(|| (ctx.category_secs / 60).to_string());
                map.entry("app".into()).or_insert_with(|| ctx.app.clone());
                if let Some(t) = &ctx.task {
                    map.entry("task".into()).or_insert_with(|| t.name.clone());
                    if let Some(est) = t.est_secs {
                        map.entry("est".into())
                            .or_insert_with(|| (est / 60).to_string());
                    }
                }
                let text = (*lines_ptr)
                    .pick(&coach, level, ctx.category_secs as usize)
                    .map(|l| fill_vars(&l, &map))
                    .unwrap_or_default();
                (*outputs_ptr).push(Action::Say(Box::new(crate::action::Say {
                    text,
                    level,
                    buttons: vec![],
                    coach,
                })));
                Ok(())
            })?,
        )?;

        api_table.set(
            "praise",
            lua.create_function(move |_, (key, _vars): (String, Value)| unsafe {
                let text = (*lines_ptr).pick_praise(&key, &serde_json::json!({}))?;
                (*outputs_ptr).push(Action::Say(Box::new(crate::action::Say {
                    text,
                    level: 0,
                    buttons: vec![],
                    coach: String::new(),
                })));
                Ok(())
            })?,
        )?;

        api_table.set(
            "level_for",
            lua.create_function(move |_, secs: u64| unsafe {
                let level = crate::escalation::compute_level(secs, &Default::default(), &*ctx_ptr);
                Ok(level)
            })?,
        )?;

        lua.globals().set("ctx", &ctx_table)?;
        lua.globals().set("api", &api_table)?;

        for coach in coaches {
            if let Some(on_tick) = &coach.on_tick {
                let _: () = on_tick.call((&ctx_table, &api_table))?;
            }
        }

        std::mem::take(&mut new_actions)
    };

    let updated_ctx: Table = lua.globals().get("ctx")?;
    let updated_state: Table = updated_ctx.get("state")?;
    if let Ok(Some(last_level)) = updated_state.get::<Option<u64>>("last_level") {
        ctx.state.insert(
            "last_level".to_string(),
            crate::context::CoachState {
                extra: serde_json::Value::Number(last_level.into()),
            },
        );
    }

    Ok(coach_actions)
}

fn build_ctx_table(lua: &Lua, ctx: &Context) -> Result<Table, LuaError> {
    let table = lua.create_table()?;
    table.set("category", ctx.category.as_str())?;
    table.set("category_secs", ctx.category_secs)?;
    table.set("idle_secs", ctx.idle_secs)?;
    table.set("app", ctx.app.clone())?;
    table.set("grace_min", ctx.grace_min)?;

    let since = lua.create_table()?;
    since.set("water_secs", ctx.since.water_secs)?;
    since.set("food_secs", ctx.since.food_secs)?;
    since.set("stretch_secs", ctx.since.stretch_secs)?;
    since.set("break_secs", ctx.since.break_secs)?;
    table.set("since", since)?;

    let state = lua.create_table()?;
    for (k, v) in &ctx.state {
        let lua_value = json_to_mlua(lua, &v.extra)?;
        state.set(k.clone(), lua_value)?;
    }
    table.set("state", state)?;

    if let Some(task) = &ctx.task {
        let task_table = lua.create_table()?;
        task_table.set("name", task.name.clone())?;
        task_table.set("est_secs", task.est_secs.unwrap_or(0))?;
        task_table.set("started_at", task.started_at.unwrap_or(0.0))?;
        table.set("task", task_table)?;
    }

    Ok(table)
}

fn json_to_mlua(lua: &Lua, value: &serde_json::Value) -> Result<Value, LuaError> {
    match value {
        serde_json::Value::Null => Ok(Value::Nil),
        serde_json::Value::Bool(b) => Ok(Value::Boolean(*b)),
        serde_json::Value::Number(n) => {
            if let Some(n) = n.as_u64() {
                Ok(Value::Integer(n as i64))
            } else if let Some(n) = n.as_f64() {
                Ok(Value::Number(n))
            } else {
                Ok(Value::Nil)
            }
        }
        serde_json::Value::String(s) => Ok(Value::String(lua.create_string(s.clone())?)),
        serde_json::Value::Array(arr) => {
            let table = lua.create_table()?;
            for (i, item) in arr.iter().enumerate() {
                table.set(i + 1, json_to_mlua(lua, item)?)?;
            }
            Ok(Value::Table(table))
        }
        serde_json::Value::Object(obj) => {
            let table = lua.create_table()?;
            for (k, v) in obj {
                table.set(k.clone(), json_to_mlua(lua, v)?)?;
            }
            Ok(Value::Table(table))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> LineStore {
        LineStore {
            distraction: LinePool {
                levels: [
                    vec![],
                    vec!["d-l1-a".into(), "d-l1-b".into()],
                    vec!["d-l2".into()],
                    vec![],
                    vec![],
                ],
            },
            initiation: LinePool {
                levels: [vec![], vec!["i-l1".into()], vec![], vec![], vec![]],
            },
            time: LinePool {
                levels: [vec![], vec!["t-l1".into()], vec![], vec![], vec![]],
            },
            body: LinePool {
                levels: [vec![], vec!["b-l1".into()], vec![], vec![], vec![]],
            },
            praise: {
                let mut m = std::collections::HashMap::new();
                m.insert("back_to_work".into(), vec!["praise!".into()]);
                m
            },
        }
    }

    #[test]
    fn pick_line_returns_correct_level() {
        let s = store();
        assert_eq!(
            s.pick_line("distraction", 1, &serde_json::json!({}))
                .unwrap(),
            "d-l1-a"
        );
        assert_eq!(
            s.pick_line("distraction", 2, &serde_json::json!({}))
                .unwrap(),
            "d-l2"
        );
    }

    #[test]
    fn pick_line_empty_level_errors() {
        let s = store();
        assert!(s
            .pick_line("distraction", 0, &serde_json::json!({}))
            .is_err());
        assert!(s
            .pick_line("distraction", 3, &serde_json::json!({}))
            .is_err());
    }

    #[test]
    fn pick_line_unknown_coach_errors() {
        let s = store();
        assert!(s.pick_line("sleep", 1, &serde_json::json!({})).is_err());
    }

    #[test]
    fn pick_rotates_and_falls_back_to_lower_levels() {
        let s = store();
        assert_eq!(s.pick("distraction", 1, 1).as_deref(), Some("d-l1-b"));
        assert_eq!(s.pick("distraction", 4, 0).as_deref(), Some("d-l2"));
        assert_eq!(s.pick("nope", 1, 0), None);
    }

    #[test]
    fn shipped_lines_load_and_fill() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lines");
        let s = LineStore::load(&dir);
        let line = s.pick("distraction", 2, 0).unwrap();
        let mut vars = std::collections::HashMap::new();
        vars.insert("mins".to_string(), "12".to_string());
        vars.insert("app".to_string(), "YouTube".to_string());
        let filled = fill_vars(&line, &vars);
        assert!(
            filled.contains("12") && filled.contains("YouTube"),
            "{filled}"
        );
        assert!(!s.praise.is_empty());
    }

    #[test]
    fn pick_praise_works() {
        let s = store();
        assert_eq!(
            s.pick_praise("back_to_work", &serde_json::json!({}))
                .unwrap(),
            "praise!"
        );
    }

    #[test]
    fn pick_praise_missing_key_errors() {
        let s = store();
        assert!(s
            .pick_praise("nonexistent", &serde_json::json!({}))
            .is_err());
    }
}
