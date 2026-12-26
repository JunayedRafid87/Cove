//! Scenes: a few lines about it, a line with `---`, and a function in HLSL that gives each point a colour.
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct About {
    pub name: String,
    pub author: String,
    /// Part of the screen's resolution it is drawn at.
    pub scale: f32,
    /// Never more frames a second than this.
    pub fps: u32,
}
impl Default for About {
    fn default() -> Self {
        About { name: String::new(), author: String::new(), scale: 0.5, fps: 60 }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The name of its file, without the ending.
    pub id: String,
    pub about: About,
    pub code: String,
    pub builtin: bool,
}

/// The biggest file that is still taken for a scene.
pub const BIGGEST: usize = 64 * 1024;

pub fn parse(id: &str, text: &str) -> Result<Scene, String> {
    if text.len() > BIGGEST {
        return Err("The file is too big for a scene.".into());
    }
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (head, code) = text.split_once("\n---\n").ok_or("There is no line with --- between the description and the drawing.")?;
    let mut about: About = toml::from_str(head).map_err(|e| format!("The description cannot be read: {}", e.message()))?;
    if about.name.trim().is_empty() {
        about.name = id.into();
    }
    about.scale = if about.scale.is_finite() { about.scale.clamp(0.1, 1.0) } else { 0.5 };
    about.fps = about.fps.clamp(1, 60);
    // Nothing from other files.
    if code.lines().any(|l| l.trim_start().strip_prefix('#').is_some_and(|l| l.trim_start().starts_with("include"))) {
        return Err("A scene cannot include other files.".into());
    }
    if !code.contains("scene") {
        return Err("There is no function called scene.".into());
    }
    Ok(Scene { id: id.into(), about, code: code.into(), builtin: false })
}

const OWN: [(&str, &str); 6] = [
    ("lighthouse", include_str!("../scenes/lighthouse.scene")),
    ("aurora", include_str!("../scenes/aurora.scene")),
    ("rain", include_str!("../scenes/rain.scene")),
    ("stars", include_str!("../scenes/stars.scene")),
    ("flow", include_str!("../scenes/flow.scene")),
    ("fireflies", include_str!("../scenes/fireflies.scene")),
];
pub fn builtin() -> Vec<Scene> {
    OWN.iter().filter_map(|(id, t)| parse(id, t).ok()).map(|s| Scene { builtin: true, ..s }).collect()
}

/// What every scene may use.
const BEFORE: &str = include_str!("../scenes/before.hlsl");
const AFTER: &str = include_str!("../scenes/after.hlsl");
/// The whole program for the graphics card. Errors count lines from the start of the scene's own part.
pub fn program(s: &Scene) -> String {
    format!("{BEFORE}\n#line 1 \"{}\"\n{}\n{AFTER}", s.id.replace(['"', '\\', '\n'], "_"), s.code)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads() {
        let s = parse("my", "name = \"Mist\"\nscale = 3\nfps = 500\n---\nfloat3 scene(float2 p, float2 uv) { return 0; }\n").unwrap();
        assert_eq!((s.about.name.as_str(), s.about.scale, s.about.fps, s.id.as_str()), ("Mist", 1.0, 60, "my"));
        assert!(program(&s).contains("#line 1 \"my\"\nfloat3 scene"));
        let s = parse("plain", "\u{feff}\r\n---\r\nfloat3 scene(float2 p, float2 uv) { return 0; }").unwrap();
        assert_eq!((s.about.name.as_str(), s.about.fps), ("plain", 60));
    }
    #[test]
    fn refuses() {
        assert!(parse("a", "float3 scene() {}").is_err());
        assert!(parse("a", "name = \n---\nscene").is_err());
        assert!(parse("a", "\n---\n # include \"x\"\nscene").is_err());
        assert!(parse("a", "\n---\nfloat4 main() {}").is_err());
        assert!(parse("a", &" ".repeat(BIGGEST + 1)).is_err());
    }
    #[test]
    fn ours_are_all_there() {
        assert_eq!(builtin().len(), OWN.len());
        assert!(builtin().iter().all(|s| s.builtin && s.about.name != s.id));
    }
}
