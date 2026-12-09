//! Fluffy Mod Manager style `modinfo.ini` (every key optional).

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModInfo {
    pub name: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub screenshot: Option<String>,
    pub category: Option<String>,
    pub addonfor: Option<String>,
}

pub fn parse(text: &str) -> ModInfo {
    let mut info = ModInfo::default();
    let text = text.trim_start_matches('\u{feff}');
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        let v = Some(v.to_string());
        match k.trim().to_ascii_lowercase().as_str() {
            "name" => info.name = v,
            "version" => info.version = v,
            "author" => info.author = v,
            "description" => info.description = v,
            "screenshot" => info.screenshot = v,
            "category" => info.category = v,
            "addonfor" => info.addonfor = v,
            _ => {}
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fluffy_style() {
        let i = parse("\u{feff}[Mod Info]\nName=queen marika\nVersion = v1.0\nScreenshot=preview.jpg\nAuthor=XTGmods\nCategory=ada\n; comment\nbogus\n");
        assert_eq!(i.name.as_deref(), Some("queen marika"));
        assert_eq!(i.version.as_deref(), Some("v1.0"));
        assert_eq!(i.screenshot.as_deref(), Some("preview.jpg"));
        assert_eq!(i.author.as_deref(), Some("XTGmods"));
        assert_eq!(i.category.as_deref(), Some("ada"));
        assert_eq!(i.description, None);
    }
}
