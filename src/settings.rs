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

#[derive(Debug)]
pub struct Settings {
    pub main: Option<Rect>,
    pub maximized: bool,
    pub last_dir: Option<PathBuf>,
    /// Page zoom factor (1.0 = 100%).
    pub zoom: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { main: None, maximized: false, last_dir: None, zoom: 1.0 }
    }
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
        let Ok(text) = std::fs::read_to_string(file()) else { return Self::default() };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return Self::default() };
        Settings {
            main: rect_from(&v["main"]),
            maximized: v["maximized"].as_bool().unwrap_or(false),
            last_dir: v["lastDir"].as_str().map(PathBuf::from),
            zoom: v["zoom"].as_f64().filter(|z| (0.25..=5.0).contains(z)).unwrap_or(1.0),
        }
    }

    pub fn save(&self) {
        let v = json!({
            "main": rect_to(self.main),
            "maximized": self.maximized,
            "zoom": self.zoom,
            "lastDir": self.last_dir.as_ref().map(|d| d.to_string_lossy().into_owned()),
        });
        let path = file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_string_pretty(&v).unwrap_or_default());
    }
}
