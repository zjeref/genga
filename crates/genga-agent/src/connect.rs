//! How to tell AI programs about Genga: what to type or paste, for `genga connect` and the window.

use crate::guide::{SKILL, STORY_SKILL};
use genga_core::{Error, Result, Value, json};
use std::path::{Path, PathBuf};

/// One program and how it learns about Genga.
pub struct Way {
    pub program: &'static str,
    /// where the text goes
    pub how: String,
    /// a command or a piece of a settings file
    pub text: String,
}

/// The program that is running, as others have to call it.
pub fn program() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or("genga".into())
}
/// The line for Claude Code.
pub fn claude_code() -> String {
    format!("claude mcp add --scope user genga -- {} mcp", quote(&program()))
}
fn quote(s: &str) -> String {
    if s.contains(' ') { format!("\"{s}\"") } else { s.into() }
}
fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap()
}
/// Every program we know the settings of.
pub fn ways() -> Vec<Way> {
    let me = program();
    let server = json!({ "command": me, "args": ["mcp"] });
    let common = pretty(&json!({ "mcpServers": { "genga": server } }));
    let mut v = vec![
        Way { program: "Claude Code", how: "run this once (or, for one project only: genga connect --write <project folder>)".into(), text: claude_code() },
        Way { program: "Claude Desktop", how: "Settings > Developer > Edit Config, add this and restart Claude".into(), text: common.clone() },
        Way { program: "Cursor", how: "put this into ~/.cursor/mcp.json, or .cursor/mcp.json in a project".into(), text: common.clone() },
        Way { program: "Codex", how: "run this once, or put the lines below into ~/.codex/config.toml".into(), text: format!("codex mcp add genga -- {} mcp\n\n[mcp_servers.genga]\ncommand = {}\nargs = [\"mcp\"]\ntool_timeout_sec = 120", quote(&me), json!(me)) },
        Way { program: "VS Code (Copilot)", how: "put this into .vscode/mcp.json of a project".into(), text: pretty(&json!({ "servers": { "genga": { "type": "stdio", "command": me, "args": ["mcp"] } } })) },
        Way { program: "Gemini CLI", how: "put this into ~/.gemini/settings.json".into(), text: common },
        Way { program: "any other MCP client", how: "a server over stdin and stdout, started with".into(), text: format!("{} mcp", quote(&me)) },
    ];
    if let Ok(distro) = std::env::var("WSL_DISTRO_NAME") {
        let text = pretty(&json!({ "mcpServers": { "genga": { "command": "wsl.exe", "args": ["-d", distro, "--", me, "mcp"] } } }));
        v.insert(2, Way { program: "Claude Desktop or Cursor on Windows, Genga in WSL", how: "put this into the program's MCP settings".into(), text });
    }
    v
}

/// Add Genga to a project: `.mcp.json` (other servers in it stay) and the skills for Claude Code.
/// Returns the files written.
pub fn write(project: &Path) -> Result<Vec<PathBuf>> {
    if !project.is_dir() {
        return Err(Error::io(project, "this folder does not exist"));
    }
    let path = project.join(".mcp.json");
    let mut v: Value = match std::fs::read_to_string(&path) {
        Ok(t) if !t.trim().is_empty() => serde_json::from_str(&t).map_err(|e| Error::io(&path, format!("is there already and not valid JSON ({e}); correct or remove it first")))?,
        _ => json!({}),
    };
    if !v.is_object() || !(v["mcpServers"].is_null() || v["mcpServers"].is_object()) {
        return Err(Error::io(&path, "is there already but does not look like an MCP settings file"));
    }
    v["mcpServers"]["genga"] = json!({ "command": program(), "args": ["mcp"] });
    let skill = project.join(".claude/skills/genga/SKILL.md");
    let story = project.join(".claude/skills/genga-story/SKILL.md");
    for (p, t) in [(&path, pretty(&v) + "\n"), (&skill, SKILL.to_string()), (&story, STORY_SKILL.to_string())] {
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| Error::io(p, e))?;
        std::fs::write(p, t).map_err(|e| Error::io(p, e))?;
    }
    Ok(vec![path, skill, story])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn other_servers_stay() {
        let d = std::env::temp_dir().join(format!("genga-connect-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(".mcp.json"), r#"{"mcpServers": {"other": {"command": "x"}}, "more": 1}"#).unwrap();
        write(&d).unwrap();
        write(&d).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(d.join(".mcp.json")).unwrap()).unwrap();
        assert_eq!((&v["mcpServers"]["other"]["command"], &v["mcpServers"]["genga"]["args"][0], &v["more"]), (&json!("x"), &json!("mcp"), &json!(1)));
        std::fs::write(d.join(".mcp.json"), "{broken").unwrap();
        assert!(write(&d).unwrap_err().to_string().contains("not valid JSON"));
        assert_eq!(std::fs::read_to_string(d.join(".mcp.json")).unwrap(), "{broken");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
