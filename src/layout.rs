use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Layout {
        let root = root.into();
        let root = std::path::absolute(&root).unwrap_or(root);
        Layout { root }
    }

    pub fn from_args(args: &[String]) -> Layout {
        if let Some(dir) = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)) {
            return Layout::new(dir);
        }
        let here = exe_dir();
        if let Some(dir) = here.as_deref().filter(|dir| is_publisher_dir(dir)) {
            return Layout::new(dir);
        }
        let Some(home) = home_root() else { return Layout::new(here.unwrap_or_else(|| PathBuf::from("."))) };
        let layout = Layout::new(home);
        let Some(old) = here.filter(|old| holds_old_install(old, &layout)) else { return layout };
        match move_install(&old, &layout) {
            Ok(()) => {
                crate::config::log(&layout, &format!("moved the install from {} to {}", old.display(), layout.root.display()));
                layout
            }
            Err(reason) => {
                let old = Layout::new(old);
                crate::config::log(&old, &format!("could not move the install to {}: {reason}", layout.root.display()));
                old
            }
        }
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn pinguu_exe(&self) -> PathBuf {
        self.bin().join("pinguu.exe")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn options_ini(&self) -> PathBuf {
        self.root.join("options.ini")
    }

    pub fn game_dir_txt(&self) -> PathBuf {
        self.root.join("game-dir.txt")
    }

    pub fn launcher_json(&self) -> PathBuf {
        self.root.join("launcher.json")
    }

    pub fn installed_json(&self) -> PathBuf {
        self.root.join("installed.json")
    }

    pub fn update_tmp(&self) -> PathBuf {
        self.root.join("update-tmp")
    }

    pub fn publisher_json(&self) -> PathBuf {
        self.root.join("publisher.json")
    }

    pub fn publish_tmp(&self) -> PathBuf {
        self.root.join("publish-tmp")
    }

    pub fn game_settings_ini(&self) -> PathBuf {
        self.data().join("7952987A").join("settings.ini")
    }

    pub fn file(&self, relative: &str) -> PathBuf {
        relative.split('/').fold(self.root.clone(), |path, part| path.join(part))
    }

}

pub const MOVED: [&str; 8] = ["bin", "cache", "data", "logs", "options.ini", "game-dir.txt", "launcher.json", "installed.json"];

pub fn home_root() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|base| !base.is_empty()).map(|base| PathBuf::from(base).join("Pinguu"))
}

pub fn is_publisher_dir(dir: &Path) -> bool {
    dir.join("publisher.json").is_file()
}

pub fn may_replace_exe(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else { return false };
    let named = |path: Option<&Path>, names: &[&str]| path.and_then(Path::file_name).is_some_and(|n| names.iter().any(|x| n.eq_ignore_ascii_case(x)));
    let cargo_build = named(Some(dir), &["release", "debug"]) && named(dir.parent(), &["target"]);
    !cargo_build && !is_publisher_dir(dir)
}

fn holds_old_install(old: &Path, layout: &Layout) -> bool {
    old.join("installed.json").is_file()
        && !layout.installed_json().is_file()
        && canonical(old) != canonical(&layout.root)
        && crate::game::running_pids(&old.join("bin").join("pinguu.exe")).is_empty()
}

pub fn move_install(old: &Path, layout: &Layout) -> Result<(), String> {
    std::fs::create_dir_all(&layout.root).map_err(|e| format!("{}: {e}", layout.root.display()))?;
    for name in MOVED {
        let from = old.join(name);
        if !from.exists() {
            continue;
        }
        let to = layout.root.join(name);
        if !to.exists() && std::fs::rename(&from, &to).is_ok() {
            continue;
        }
        copy_tree(&from, &to)?;
        let removed = if from.is_dir() { std::fs::remove_dir_all(&from) } else { std::fs::remove_file(&from) };
        removed.map_err(|e| format!("{}: {e}", from.display()))?;
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    if from.is_file() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        return std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{} -> {}: {e}", from.display(), to.display()));
    }
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        copy_tree(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from))
}

pub fn canonical(path: &Path) -> PathBuf {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = full.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn moves_an_old_install() {
        let base = std::env::temp_dir().join(format!("pinguu-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let old = base.join("old");
        write(old.join("bin").join("pinguu.exe"), b"exe");
        write(old.join("data").join("7952987A").join("settings.ini"), b"x = 1");
        write(old.join("options.ini"), b"game_dir = g");
        write(old.join("installed.json"), b"{}");
        write(old.join("pinguu-launcher.exe"), b"launcher");
        write(old.join("cache").join("pipelines").join("a.bin"), b"full");
        let layout = Layout::new(base.join("new"));
        write(layout.cache().join("pipelines").join("a.bin"), b"partial");
        assert!(holds_old_install(&old, &layout));
        move_install(&old, &layout).unwrap();
        assert_eq!(std::fs::read(layout.pinguu_exe()).unwrap(), b"exe");
        assert_eq!(std::fs::read(layout.game_settings_ini()).unwrap(), b"x = 1");
        assert_eq!(std::fs::read(layout.cache().join("pipelines").join("a.bin")).unwrap(), b"full");
        assert!(layout.installed_json().is_file() && layout.options_ini().is_file());
        assert!(!old.join("bin").exists() && !old.join("cache").exists() && !old.join("installed.json").exists());
        assert!(old.join("pinguu-launcher.exe").is_file());
        assert!(!holds_old_install(&old, &layout));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn replaceable_exes() {
        assert!(may_replace_exe(Path::new(r"C:\Games\Pinguu\pinguu-launcher.exe")));
        assert!(!may_replace_exe(Path::new(r"E:\PR-X\victory-launcher\target\release\pinguu-launcher.exe")));
        assert!(!may_replace_exe(Path::new(r"E:\x\target\debug\pinguu-launcher.exe")));
    }
}
