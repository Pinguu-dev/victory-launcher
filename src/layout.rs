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
        let given = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).map(PathBuf::from);
        match given {
            Some(dir) => Layout::new(dir),
            None => Layout::new(exe_dir().unwrap_or_else(|| PathBuf::from("."))),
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

    pub fn holds_exe(&self, exe: &Path) -> bool {
        let parent = exe.parent().map(canonical);
        parent.is_some_and(|dir| dir == canonical(&self.root))
    }
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from))
}

pub fn canonical(path: &Path) -> PathBuf {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = full.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase())
}
