//! Window placement and preferences, stored as JSON in %LOCALAPPDATA%\GFMViewer.

use std::path::PathBuf;

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Default)]
pub struct Settings {
    pub main: Option<Rect>,
    pub maximized: bool,
    pub toc: Option<Rect>,
    pub toc_visible: bool,
    pub last_dir: Option<PathBuf>,
}

fn file() -> PathBuf {
    crate::shell::data_dir().join("settings.json")
}

fn rect_from(v: &Value) -> Option<Rect> {
    let a = v.as_array()?;
    let n = |i: usize| a.get(i).and_then(Value::as_i64);
    let (w, h) = (n(2)?, n(3)?);
    (w >= 100 && h >= 100).then(|| Rect { x: n(0).unwrap_or(0) as i32, y: n(1).unwrap_or(0) as i32, w: w as u32, h: h as u32 })
}

fn rect_to(r: Option<Rect>) -> Value {
    r.map_or(Value::Null, |r| json!([r.x, r.y, r.w, r.h]))
}

impl Settings {
    pub fn load() -> Self {
        // The contents window is shown until the user closes it.
        let first_run = Settings { toc_visible: true, ..Self::default() };
        let Ok(text) = std::fs::read_to_string(file()) else { return first_run };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return first_run };
        Settings {
            main: rect_from(&v["main"]),
            maximized: v["maximized"].as_bool().unwrap_or(false),
            toc: rect_from(&v["toc"]),
            toc_visible: v["tocVisible"].as_bool().unwrap_or(true),
            last_dir: v["lastDir"].as_str().map(PathBuf::from),
        }
    }

    pub fn save(&self) {
        let v = json!({
            "main": rect_to(self.main),
            "maximized": self.maximized,
            "toc": rect_to(self.toc),
            "tocVisible": self.toc_visible,
            "lastDir": self.last_dir.as_ref().map(|d| d.to_string_lossy().into_owned()),
        });
        let path = file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_string_pretty(&v).unwrap_or_default());
    }
}
