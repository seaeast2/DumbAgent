//! Instructions are model context only. Project files never configure a runner or grant access.
use crate::Runtime;
use std::path::{Component, Path};

impl Runtime {
    pub(crate) fn guidance(&self, file: &str) -> String {
        let mut dirs = vec![String::new()];
        let mut prefix = String::new();
        let parent = Path::new(file).parent().unwrap_or_else(|| Path::new(""));
        if parent.components().count() <= 16 {
            for part in parent.components() {
                let Component::Normal(name) = part else {
                    return String::new();
                };
                let Some(name) = name.to_str() else {
                    return String::new();
                };
                prefix.push_str(name);
                prefix.push('/');
                dirs.push(prefix.clone());
            }
        }
        let mut entries = vec![];
        for dir in dirs {
            for name in ["AGENTS.md", "CLAUDE.md"] {
                if name == "CLAUDE.md" && !self.config.claude_md {
                    continue;
                }
                let relative = format!("{dir}{name}");
                if let Ok(data) = self.local.read_attachment(&relative, 64 * 1024)
                    && let Ok(text) = String::from_utf8(data)
                {
                    entries.push((relative, text));
                }
            }
        }
        // Preserve the source and part of each nested instruction, even under a small context.
        let limit = 1600 / entries.len().max(1);
        let mut result = String::new();
        for (name, text) in entries {
            let end = text.floor_char_boundary(text.len().min(limit));
            result.push_str(&format!("\n[{name}]\n{}", &text[..end]));
            if end < text.len() {
                result.push('…');
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::{Config, Runtime};
    use std::fs;

    #[test]
    fn guidance_chain_is_local_ordered_and_opt_in() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("project");
        fs::create_dir_all(root.join("src/detail"))?;
        fs::write(root.join("AGENTS.md"), "A".repeat(2000))?;
        fs::write(root.join("src/AGENTS.md"), "중간 규칙")?;
        fs::write(root.join("src/detail/AGENTS.md"), "세부 규칙")?;
        fs::write(root.join("src/detail/CLAUDE.md"), "선택 지침")?;
        fs::write(tmp.path().join("AGENTS.md"), "밖의 지침")?;
        let mut rt = Runtime::open(Config {
            workspace: root,
            data_dir: tmp.path().join("data"),
            ..Default::default()
        })?;
        let file = "src/detail/x.rs";
        let text = rt.guidance(file);
        assert!(text.find("[AGENTS.md]").unwrap() < text.find("중간 규칙").unwrap());
        assert!(text.find("중간 규칙").unwrap() < text.find("세부 규칙").unwrap());
        assert!(!text.contains("선택 지침"));
        assert!(!rt.guidance("x.rs").contains("세부 규칙"));
        assert!(!rt.guidance("../x.rs").contains("밖의 지침"));
        rt.config.claude_md = true;
        assert!(rt.guidance(file).contains("선택 지침"));
        Ok(())
    }
}
