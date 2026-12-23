use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

pub const SESSION_ID: &str = "case-session";

#[derive(Deserialize)]
pub struct CaseFile {
    pub form: u32,
    pub cases: Vec<Case>,
}

#[derive(Clone, Deserialize)]
pub struct Case {
    pub name: String,
    pub rules: Vec<String>,
    pub mode: String,
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub make: Vec<MakeEntry>,
    pub turns: Vec<Turn>,
}

#[derive(Clone, Deserialize)]
pub struct MakeEntry {
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub target: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Turn {
    pub messages: Vec<Message>,
    #[serde(default)]
    pub after: Vec<Message>,
}

#[derive(Clone, Deserialize)]
pub struct Message {
    pub method: String,
    pub params: Value,
    #[serde(default)]
    pub times: Option<usize>,
    #[serde(default)]
    pub expect: Option<String>,
    #[serde(default)]
    pub card: Option<Value>,
}

pub fn system_supported(case: &Case) -> bool {
    match case.system.as_deref() {
        None => true,
        Some("windows") => cfg!(windows),
        Some("unix") => !cfg!(windows),
        Some(_) => false,
    }
}

#[derive(Clone)]
pub struct Marks {
    project: PathBuf,
    outside: PathBuf,
    session: String,
}

impl Marks {
    pub fn new(project: PathBuf, outside: PathBuf, session: String) -> Self {
        Self {
            project,
            outside,
            session,
        }
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    pub fn project_text(&self) -> String {
        self.project.to_string_lossy().into_owned()
    }

    pub fn session(&self) -> String {
        self.session.clone()
    }

    pub fn replace_text(&self, text: &str, copy: usize) -> String {
        let project = self.project.to_string_lossy().into_owned();
        let outside = self.outside.to_string_lossy().into_owned();
        let replacements = [
            ("{project-no-drive}", no_drive(&self.project)),
            ("{outside-no-drive}", no_drive(&self.outside)),
            ("{project}", project),
            ("{outside}", outside),
            ("{session}", self.session.clone()),
            ("{n}", copy.to_string()),
        ];
        let mut result = text.to_owned();
        for (mark, value) in replacements {
            result = result.replace(mark, &value);
        }
        result
    }
}

pub fn replace_value(value: &mut Value, marks: &Marks, copy: usize) {
    match value {
        Value::String(text) => *text = marks.replace_text(text, copy),
        Value::Array(items) => {
            for item in items {
                replace_value(item, marks, copy);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                replace_value(item, marks, copy);
            }
        }
        _ => {}
    }
}

#[cfg(windows)]
fn no_drive(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.find('\\') {
        Some(index) => text[index..].to_owned(),
        None => text.into_owned(),
    }
}

#[cfg(not(windows))]
fn no_drive(_path: &Path) -> String {
    String::new()
}

pub fn make_entries(case: &Case, marks: &Marks) -> Result<Option<Vec<DirLink>>, String> {
    let mut guards = Vec::new();
    for entry in &case.make {
        let path = make_path(&marks.replace_text(&entry.path, 1), marks.project());
        match entry.kind.as_str() {
            "folder" => {
                fs::create_dir_all(&path)
                    .map_err(|error| format!("create folder {}: {error}", path.display()))?;
            }
            "file" => {
                create_parent(&path)?;
                fs::write(&path, b"")
                    .map_err(|error| format!("create file {}: {error}", path.display()))?;
            }
            "link" => {
                let target_text = entry
                    .target
                    .as_deref()
                    .ok_or_else(|| format!("link {} has no target", path.display()))?;
                let target = make_path(&marks.replace_text(target_text, 1), marks.project());
                create_parent(&path)?;
                match DirLink::create(&target, &path) {
                    Ok(guard) => guards.push(guard),
                    Err(error) => {
                        eprintln!(
                            "skipping approval case {:?}: cannot make link {}: {error}",
                            case.name,
                            path.display()
                        );
                        return Ok(None);
                    }
                }
            }
            other => return Err(format!("unknown make kind {other}")),
        }
    }
    Ok(Some(guards))
}

fn make_path(text: &str, project: &Path) -> PathBuf {
    let path = Path::new(text);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project.join(path)
    }
}

fn create_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create parent {}: {error}", parent.display()))?;
    }
    Ok(())
}

pub struct DirLink {
    path: PathBuf,
}

impl DirLink {
    fn create(target: &Path, link: &Path) -> std::io::Result<Self> {
        create_dir_link(target, link)?;
        Ok(Self {
            path: link.to_path_buf(),
        })
    }
}

impl Drop for DirLink {
    fn drop(&mut self) {
        remove_dir_link(&self.path);
    }
}

#[cfg(windows)]
fn create_dir_link(target: &Path, link: &Path) -> std::io::Result<()> {
    let link_text = link.to_string_lossy().replace('/', "\\");
    let target_text = target.to_string_lossy().replace('/', "\\");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link_text)
        .arg(&target_text)
        .status()?;
    if status.success() {
        return Ok(());
    }
    std::os::windows::fs::symlink_dir(Path::new(&target_text), Path::new(&link_text))
}

#[cfg(unix)]
fn create_dir_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn remove_dir_link(link: &Path) {
    let _ = fs::remove_dir(link);
}

#[cfg(unix)]
fn remove_dir_link(link: &Path) {
    let _ = fs::remove_file(link);
}
