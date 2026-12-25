use std::ffi::OsString;
use std::fmt;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use toml::Spanned;
use toml::de::{DeTable, DeValue};

const FILE_NAME: &str = "config.toml";

// Every top-level name designed so far. Only music_folders is read yet; the
// others are listed so a valid config never warns about them.
const KNOWN_SETTINGS: &[&str] = &["music_folders", "theme", "volume_levelling", "keys", "eq"];

/// What the config reading depends on from the outside, passed in so tests
/// never touch the real home folder or the process environment.
#[derive(Debug, Clone)]
pub struct Env {
    pub home: PathBuf,
    pub xdg_config_home: Option<OsString>,
    pub xdg_data_home: Option<OsString>,
    pub xdg_cache_home: Option<OsString>,
}

impl Env {
    pub fn from_process() -> Option<Self> {
        Some(Self {
            home: std::env::home_dir()?,
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME"),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            xdg_cache_home: std::env::var_os("XDG_CACHE_HOME"),
        })
    }

    pub fn config_dir(&self) -> PathBuf {
        self.xdg_dir(&self.xdg_config_home, ".config")
    }

    /// Kept data that must survive clearing a cache: the library database.
    pub fn data_dir(&self) -> PathBuf {
        self.xdg_dir(&self.xdg_data_home, ".local/share")
    }

    pub fn library_database(&self) -> PathBuf {
        self.data_dir().join("library.db")
    }

    /// Album art thumbnails: safe to delete, rebuilt by the next scan.
    pub fn art_cache(&self) -> PathBuf {
        self.xdg_dir(&self.xdg_cache_home, ".cache").join("art")
    }

    fn xdg_dir(&self, set: &Option<OsString>, fallback: &str) -> PathBuf {
        match set {
            // The XDG standard says to ignore an empty or relative value.
            Some(dir) if Path::new(dir).is_absolute() => Path::new(dir).join("calando"),
            _ => self.home.join(fallback).join("calando"),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir().join(FILE_NAME)
    }

    /// The path as people write it: "~/..." inside the home folder.
    fn display(&self, path: &Path) -> String {
        match path.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }

    fn expand(&self, folder: &str) -> Option<PathBuf> {
        if folder == "~" {
            Some(self.home.clone())
        } else if let Some(rest) = folder.strip_prefix("~/") {
            Some(self.home.join(rest))
        } else if Path::new(folder).is_absolute() {
            Some(PathBuf::from(folder))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub music_folders: Vec<PathBuf>,
    pub volume_levelling: Levelling,
}

/// Which ReplayGain values level the volume (`docs/design.md`, settings page).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Levelling {
    Off,
    Track,
    /// Album values, or the track's when the file has none.
    #[default]
    Album,
}

impl Levelling {
    pub fn name(self) -> &'static str {
        match self {
            Levelling::Off => "off",
            Levelling::Track => "track",
            Levelling::Album => "album",
        }
    }
}

/// A problem found while reading the config. Shown as "file:line:column: message",
/// or "file: message" when it is about the whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub file: String,
    pub position: Option<(usize, usize)>,
    pub message: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.position {
            Some((line, column)) => write!(f, "{}:{line}:{column}: {}", self.file, self.message),
            None => write!(f, "{}: {}", self.file, self.message),
        }
    }
}

/// Reads config.toml. Never fails: anything that cannot be read becomes a
/// warning and the default is used. Never creates or changes the file.
pub fn load(env: &Env) -> (Config, Vec<Warning>) {
    let path = env.config_file();
    let file = env.display(&path);
    match std::fs::read_to_string(&path) {
        Ok(text) => Reader {
            env,
            file,
            text: &text,
            warnings: Vec::new(),
        }
        .read(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Config::default(), Vec::new()),
        Err(e) => {
            let reason = match e.kind() {
                io::ErrorKind::PermissionDenied => "permission denied".to_string(),
                _ => e.to_string(),
            };
            let message = format!("cannot be read ({reason}). All settings use their defaults.");
            (
                Config::default(),
                vec![Warning {
                    file,
                    position: None,
                    message,
                }],
            )
        }
    }
}

struct Reader<'a> {
    env: &'a Env,
    file: String,
    text: &'a str,
    warnings: Vec<Warning>,
}

impl Reader<'_> {
    fn read(mut self) -> (Config, Vec<Warning>) {
        let table = match DeTable::parse(self.text) {
            Ok(table) => table.into_inner(),
            Err(e) => {
                let message = format!(
                    "{}. All settings use their defaults until this is fixed.",
                    e.message().trim_end_matches('.')
                );
                let span = e.span().unwrap_or(0..0);
                self.warn(span, message);
                return (Config::default(), self.warnings);
            }
        };

        let mut config = Config::default();
        for (key, value) in &table {
            match key.get_ref().as_ref() {
                "music_folders" => config.music_folders = self.music_folders(value),
                "volume_levelling" => config.volume_levelling = self.volume_levelling(value),
                name if KNOWN_SETTINGS.contains(&name) => {}
                name => self.warn(key.span(), format!("unknown setting \"{name}\"; ignored")),
            }
        }
        self.warnings.sort_by_key(|w| w.position);
        (config, self.warnings)
    }

    fn volume_levelling(&mut self, value: &Spanned<DeValue>) -> Levelling {
        let all = [Levelling::Off, Levelling::Track, Levelling::Album];
        let found = match value.get_ref() {
            DeValue::String(name) => all.into_iter().find(|l| l.name() == name.as_ref()),
            _ => None,
        };
        found.unwrap_or_else(|| {
            self.warn(
                value.span(),
                "volume_levelling must be \"off\", \"track\" or \"album\"; \"album\" is used"
                    .to_string(),
            );
            Levelling::default()
        })
    }

    fn music_folders(&mut self, value: &Spanned<DeValue>) -> Vec<PathBuf> {
        let DeValue::Array(items) = value.get_ref() else {
            self.warn(
                value.span(),
                "music_folders must be a list, like music_folders = [\"~/Music\"]; no music folders are used"
                    .to_string(),
            );
            return Vec::new();
        };
        let mut folders = Vec::new();
        for item in items.iter() {
            let DeValue::String(folder) = item.get_ref() else {
                let raw = &self.text[item.span()];
                self.warn(
                    item.span(),
                    format!("music folder {raw} is not text in quotes; skipped"),
                );
                continue;
            };
            let Some(path) = self.env.expand(folder) else {
                self.warn(
                    item.span(),
                    format!("music folder \"{folder}\" is not a full path (start it with / or ~); skipped"),
                );
                continue;
            };
            if !path.is_dir() {
                self.warn(
                    item.span(),
                    format!("music folder \"{folder}\" does not exist; skipped"),
                );
                continue;
            }
            folders.push(path);
        }
        folders
    }

    fn warn(&mut self, span: Range<usize>, message: String) {
        let position = Some(line_and_column(self.text, span.start));
        self.warnings.push(Warning {
            file: self.file.clone(),
            position,
            message,
        });
    }
}

/// 1-based line and column of a byte offset; columns count characters, not bytes.
fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[line_start..].chars().count() + 1)
}

#[cfg(test)]
mod tests {
    use super::line_and_column;

    #[test]
    fn columns_count_characters_not_bytes() {
        assert_eq!(line_and_column("a = \"Žluť\"\nb = 1", 0), (1, 1));
        assert_eq!(line_and_column("a = \"Žluť\" x", 13), (1, 12));
        assert_eq!(line_and_column("a = 1\nb = 2", 6), (2, 1));
    }
}
