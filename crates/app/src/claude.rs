//! Claude on the desktop, two ways:
//!
//! - **Claude Code hooks** (`nagatha hook`): Claude Code runs this on its lifecycle
//!   events; the pet thinks while Claude works, jumps when Claude needs you, and reads
//!   out the end of Claude's answer when it finishes.
//! - **Chat**: click the pet, type, Enter. The message goes to `claude -p` (your
//!   Claude Code login, a small fast model, no tools) with Nagatha's persona, and the
//!   answer comes back in her speech bubble with a matching animation.
//!
//! Everything reaches the daemon as a [`PetMsg`] over its control socket, so the
//! event loop never blocks on Claude.

use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Set in the environment of the chat's own `claude` process, so its hooks (if the
/// user installed ours globally) do not make the pet react to herself.
const CHAT_ENV: &str = "NAGATHA_CHAT";

/// Who she is, unless the skin's `persona` says otherwise.
const DEFAULT_CHARACTER: &str = "Jesteś Nagatha: mała, złośliwa, ale w gruncie rzeczy kochana \
maskotka, która siedzi na pulpicie użytkownika i pilnuje, żeby nie odpływał (ma ADHD). \
Masz charakter: sarkazm, troska, trochę dramatu.";

/// How she must answer, whatever her character: these keep the bubble and animations working.
const RULES: &str = "Odpowiadasz w dymku komiksowym na pulpicie, więc maksymalnie 2 krótkie \
zdania (do ~200 znaków), w języku użytkownika, bez markdown, list i emoji. \
Jesteś postacią, nie prawdziwą osobą: nie podajesz się za żadnego prawdziwego człowieka \
i nie wypowiadasz się w czyimś imieniu o jego prawdziwym życiu. \
Zawsze zacznij od dokładnie jednego tagu nastroju: [happy], [sad], [angry], [think], \
[surprised], [wave] albo [talk].";

fn system_prompt(character: Option<&str>) -> String {
    format!(
        "{}\n\n{RULES}",
        character.unwrap_or(DEFAULT_CHARACTER).trim()
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "pet", rename_all = "snake_case")]
pub enum PetMsg {
    /// A Claude Code lifecycle event.
    Hook { event: String, text: Option<String> },
    /// Say something to the pet (as if typed into her bubble).
    Chat { text: String },
    /// Claude's answer to a chat message.
    Answer {
        text: String,
        session: Option<String>,
        error: bool,
    },
}

pub fn send(sock: &Path, msg: &PetMsg) -> std::io::Result<()> {
    let mut s = UnixStream::connect(sock)?;
    s.set_write_timeout(Some(Duration::from_millis(500)))?;
    s.write_all(&serde_json::to_vec(msg)?)?;
    s.shutdown(std::net::Shutdown::Write)
}

/// Mood tag at the start of an answer -> (animation, text without the tag).
pub fn split_mood(answer: &str) -> (Option<&'static str>, String) {
    let t = answer.trim();
    if let Some(rest) = t.strip_prefix('[') {
        if let Some((tag, text)) = rest.split_once(']') {
            let anim = match tag.trim().to_lowercase().as_str() {
                "happy" => Some("happy"),
                "sad" => Some("disappointed"),
                "angry" => Some("meltdown"),
                "think" => Some("think"),
                "surprised" => Some("surprised"),
                "wave" => Some("wave"),
                "talk" => Some("talk"),
                _ => None,
            };
            if anim.is_some() {
                return (anim, text.trim().to_string());
            }
        }
    }
    (None, t.to_string())
}

/// Cut `s` to at most `max` characters on a word boundary, with an ellipsis.
pub fn clip(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let cut: String = s.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
    format!("{}…", cut.trim_end_matches([',', '.', ':', ';']))
}

/// Ask Claude in a background thread; the answer arrives on the socket as
/// [`PetMsg::Answer`].
pub fn ask(text: String, session: Option<String>, sock: PathBuf, character: Option<String>) {
    std::thread::spawn(move || {
        let prompt = system_prompt(character.as_deref());
        let msg = match run_claude(&text, session.as_deref(), &prompt) {
            Ok((answer, sid)) => PetMsg::Answer {
                text: answer,
                session: sid.or(session),
                error: false,
            },
            Err(e) => PetMsg::Answer {
                text: e,
                session,
                error: true,
            },
        };
        let _ = send(&sock, &msg);
    });
}

fn run_claude(
    text: &str,
    session: Option<&str>,
    system: &str,
) -> Result<(String, Option<String>), String> {
    // Chats live in their own directory so they stay out of your projects' /resume lists.
    let dir = dirs::state_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("nagatha")
        .join("chat");
    let _ = std::fs::create_dir_all(&dir);
    let model = std::env::var("NAGATHA_CLAUDE_MODEL").unwrap_or_else(|_| "haiku".into());
    let mut cmd = std::process::Command::new("claude");
    cmd.current_dir(&dir)
        .env(CHAT_ENV, "1")
        .env("MAX_THINKING_TOKENS", "0")
        .args(["-p", "--output-format", "json", "--model", &model])
        // A bubble needs no tools, plugins, hooks or skills; skipping them makes each
        // message ~10x cheaper and twice as fast.
        .args([
            "--tools",
            "",
            "--setting-sources",
            "",
            "--strict-mcp-config",
        ])
        .args(["--disable-slash-commands", "--system-prompt", system]);
    if let Some(s) = session {
        cmd.args(["--resume", s]);
    }
    let out = cmd
        .arg("--")
        .arg(text)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("[sad] Nie mogę odpalić `claude` ({e}). Masz Claude Code w PATH?"))?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| {
        let err = String::from_utf8_lossy(&out.stderr);
        format!("[sad] Claude milczy. {}", clip(err.trim(), 120))
    })?;
    let result = v["result"].as_str().unwrap_or_default().to_string();
    if v["is_error"].as_bool().unwrap_or(false) || result.is_empty() {
        return Err(format!("[sad] {}", clip(&result, 160)));
    }
    Ok((result, v["session_id"].as_str().map(str::to_string)))
}

/// `nagatha hook`: called by Claude Code with the event JSON on stdin. Must be quick
/// and must never fail loudly, because it runs inside someone else's session.
pub fn run_hook(sock: &Path) {
    if std::env::var_os(CHAT_ENV).is_some() {
        return;
    }
    let mut input = String::new();
    let _ = std::io::stdin().take(1 << 20).read_to_string(&mut input);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&input) else {
        return;
    };
    let event = v["hook_event_name"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let text = match event.as_str() {
        "Notification" => v["message"].as_str().map(str::to_string),
        "PreToolUse" => tool_summary(&v),
        "Stop" => v["last_assistant_message"]
            .as_str()
            .map(str::to_string)
            .or_else(|| {
                v["transcript_path"]
                    .as_str()
                    .and_then(|p| last_assistant_text(Path::new(p)))
            }),
        _ => None,
    };
    let _ = send(sock, &PetMsg::Hook { event, text });
}

/// "Bash: cargo build", "Edit: main.rs"... for the tools worth showing.
fn tool_summary(v: &serde_json::Value) -> Option<String> {
    let tool = v["tool_name"].as_str()?;
    let input = &v["tool_input"];
    let file = |k: &str| {
        input[k].as_str().map(|p| {
            Path::new(p)
                .file_name()
                .map_or(p.to_string(), |f| f.to_string_lossy().into())
        })
    };
    let detail = match tool {
        "Bash" => input["command"].as_str().map(|c| clip(c, 40)),
        "Edit" | "Write" | "Read" | "NotebookEdit" => file("file_path"),
        "WebSearch" => input["query"].as_str().map(|q| clip(q, 40)),
        "WebFetch" => input["url"].as_str().map(|u| clip(u, 40)),
        "Grep" | "Glob" => input["pattern"].as_str().map(|q| clip(q, 30)),
        _ => None,
    }?;
    Some(format!("{tool}: {detail}"))
}

/// The text of the last assistant message in a Claude Code transcript (JSONL).
/// Reads only the tail of the file; transcripts grow large.
fn last_assistant_text(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(512 * 1024);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = String::new();
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    buf.push_str(&String::from_utf8_lossy(&bytes));
    for line in buf.lines().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v["type"] != "assistant" {
            continue;
        }
        let text: Vec<&str> = v["message"]["content"]
            .as_array()?
            .iter()
            .filter(|c| c["type"] == "text")
            .filter_map(|c| c["text"].as_str())
            .collect();
        if !text.is_empty() {
            return Some(text.join(" "));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mood_tags_pick_an_animation() {
        assert_eq!(
            split_mood("[happy] Hej!"),
            (Some("happy"), "Hej!".to_string())
        );
        assert_eq!(
            split_mood("[angry]\nZnowu?"),
            (Some("meltdown"), "Znowu?".to_string())
        );
        assert_eq!(split_mood("bez tagu"), (None, "bez tagu".to_string()));
        assert_eq!(split_mood("[nope] x"), (None, "[nope] x".to_string()));
    }

    #[test]
    fn a_skin_persona_replaces_the_character_but_keeps_the_rules() {
        let p = system_prompt(Some("Jesteś Kot."));
        assert!(p.starts_with("Jesteś Kot.") && p.contains("[happy]"));
        assert!(system_prompt(None).contains("Nagatha"));
    }

    #[test]
    fn clipping_keeps_whole_words() {
        assert_eq!(clip("krótko", 20), "krótko");
        assert_eq!(clip("ala ma kota i psa", 10), "ala ma…");
        assert_eq!(clip("a\n\n  b", 10), "a b");
    }

    #[test]
    fn messages_round_trip_and_do_not_look_like_ctl_commands() {
        let m = PetMsg::Hook {
            event: "Stop".into(),
            text: Some("done".into()),
        };
        let j = serde_json::to_string(&m).unwrap();
        assert!(j.contains("\"pet\":\"hook\""), "{j}");
        assert!(serde_json::from_str::<nagatha_core::CtlCommand>(&j).is_err());
    }

    #[test]
    fn transcript_tail_finds_the_last_answer() {
        let dir = std::env::temp_dir().join(format!("nagatha-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.jsonl");
        std::fs::write(
            &p,
            concat!(
                r#"{"type":"user","message":{"content":"hi"}}"#,
                "\n",
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"first"}]}}"#,
                "\n",
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash"}]}}"#,
                "\n",
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Gotowe."}]}}"#,
                "\n"
            ),
        )
        .unwrap();
        assert_eq!(last_assistant_text(&p).as_deref(), Some("Gotowe."));
        let _ = std::fs::remove_dir_all(dir);
    }
}
