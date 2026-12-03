//! Resource pack and shader pack manager for Horizon Offline.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const RESOURCEPACKS_FILE: &str = "resourcepacks.json";

/// Resource pack metadata
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourcePack {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub description: Option<String>,
    pub enabled: bool,
    pub priority: usize, // Lower = higher priority (loads last)
    pub pack_format: Option<u32>,
    pub file_size: u64,
}

impl ResourcePack {
    pub fn new(id: String, name: String, path: PathBuf) -> Self {
        let file_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self {
            id,
            name,
            path,
            description: None,
            enabled: false,
            priority: 0,
            pack_format: None,
            file_size,
        }
    }

    pub fn validate_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 32
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    pub fn format_size(&self) -> String {
        if self.file_size >= 1_048_576 {
            format!("{:.1} MB", self.file_size as f64 / 1_048_576.0)
        } else if self.file_size >= 1024 {
            format!("{:.1} KB", self.file_size as f64 / 1024.0)
        } else {
            format!("{} B", self.file_size)
        }
    }
}

/// Shader pack metadata
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ShaderPack {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub file_size: u64,
}

impl ShaderPack {
    pub fn new(id: String, name: String, path: PathBuf) -> Self {
        let file_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self {
            id,
            name,
            path,
            enabled: false,
            file_size,
        }
    }

    pub fn validate_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 32
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    pub fn format_size(&self) -> String {
        if self.file_size >= 1_048_576 {
            format!("{:.1} MB", self.file_size as f64 / 1_048_576.0)
        } else if self.file_size >= 1024 {
            format!("{:.1} KB", self.file_size as f64 / 1024.0)
        } else {
            format!("{} B", self.file_size)
        }
    }
}

/// Resource pack manager
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourcePackManager {
    packs: Vec<ResourcePack>,
    shaders: Vec<ShaderPack>,
}

impl ResourcePackManager {
    pub fn load(root: &Path) -> Self {
        let path = root.join(RESOURCEPACKS_FILE);
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(mgr) = serde_json::from_str::<ResourcePackManager>(&content) {
                return mgr;
            }
        }
        Self::default()
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = root.join(RESOURCEPACKS_FILE);
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, content).map_err(|e| e.to_string())
    }

    pub fn packs(&self) -> &[ResourcePack] {
        &self.packs
    }

    pub fn shaders(&self) -> &[ShaderPack] {
        &self.shaders
    }

    pub fn get_pack(&self, id: &str) -> Option<&ResourcePack> {
        self.packs.iter().find(|p| p.id == id)
    }

    pub fn get_pack_mut(&mut self, id: &str) -> Option<&mut ResourcePack> {
        self.packs.iter_mut().find(|p| p.id == id)
    }

    pub fn get_shader(&self, id: &str) -> Option<&ShaderPack> {
        self.shaders.iter().find(|s| s.id == id)
    }

    pub fn get_shader_mut(&mut self, id: &str) -> Option<&mut ShaderPack> {
        self.shaders.iter_mut().find(|s| s.id == id)
    }

    pub fn add_pack(&mut self, pack: ResourcePack) -> Result<(), String> {
        if !ResourcePack::validate_id(&pack.id) {
            return Err("Invalid pack ID".into());
        }
        if self.packs.iter().any(|p| p.id == pack.id) {
            return Err("Pack ID already exists".into());
        }
        self.packs.push(pack);
        Ok(())
    }

    pub fn add_shader(&mut self, shader: ShaderPack) -> Result<(), String> {
        if !ShaderPack::validate_id(&shader.id) {
            return Err("Invalid shader ID".into());
        }
        if self.shaders.iter().any(|s| s.id == shader.id) {
            return Err("Shader ID already exists".into());
        }
        self.shaders.push(shader);
        Ok(())
    }

    pub fn remove_pack(&mut self, id: &str) -> Result<(), String> {
        let idx = self.packs.iter().position(|p| p.id == id).ok_or("Pack not found")?;
        self.packs.remove(idx);
        Ok(())
    }

    pub fn remove_shader(&mut self, id: &str) -> Result<(), String> {
        let idx = self.shaders.iter().position(|s| s.id == id).ok_or("Shader not found")?;
        self.shaders.remove(idx);
        Ok(())
    }

    pub fn toggle_pack(&mut self, id: &str) -> Result<(), String> {
        let pack = self.get_pack_mut(id).ok_or("Pack not found")?;
        pack.enabled = !pack.enabled;
        Ok(())
    }

    pub fn toggle_shader(&mut self, id: &str) -> Result<(), String> {
        let shader = self.get_shader_mut(id).ok_or("Shader not found")?;
        shader.enabled = !shader.enabled;
        Ok(())
    }

    pub fn move_pack_up(&mut self, id: &str) -> Result<(), String> {
        let idx = self.packs.iter().position(|p| p.id == id).ok_or("Pack not found")?;
        if idx > 0 {
            self.packs.swap(idx, idx - 1);
            // Update priorities
            for (i, p) in self.packs.iter_mut().enumerate() {
                p.priority = i;
            }
        }
        Ok(())
    }

    pub fn move_pack_down(&mut self, id: &str) -> Result<(), String> {
        let idx = self.packs.iter().position(|p| p.id == id).ok_or("Pack not found")?;
        if idx + 1 < self.packs.len() {
            self.packs.swap(idx, idx + 1);
            for (i, p) in self.packs.iter_mut().enumerate() {
                p.priority = i;
            }
        }
        Ok(())
    }

    /// Scan resourcepacks folder for new packs
    pub fn scan_resourcepacks_dir(&mut self, mc_dir: &Path) -> usize {
        let rp_dir = mc_dir.join("resourcepacks");
        if !rp_dir.exists() {
            return 0;
        }
        let mut added = 0;
        if let Ok(entries) = fs::read_dir(&rp_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "zip") {
                    let name = path.file_stem().unwrap().to_string_lossy().to_string();
                    let id = name.chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .collect::<String>();
                    if !self.packs.iter().any(|p| p.path == path) {
                        let mut pack = ResourcePack::new(id, name, path);
                        // Try to read pack.mcmeta for format
                        if let Ok(format) = read_pack_format(&path) {
                            pack.pack_format = Some(format);
                        }
                        self.add_pack(pack).ok();
                        added += 1;
                    }
                }
            }
        }
        added
    }

    /// Scan shaderpacks folder for new shaders
    pub fn scan_shaderpacks_dir(&mut self, mc_dir: &Path) -> usize {
        let sp_dir = mc_dir.join("shaderpacks");
        if !sp_dir.exists() {
            return 0;
        }
        let mut added = 0;
        if let Ok(entries) = fs::read_dir(&sp_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "zip") {
                    let name = path.file_stem().unwrap().to_string_lossy().to_string();
                    let id = name.chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .collect::<String>();
                    if !self.shaders.iter().any(|s| s.path == path) {
                        let shader = ShaderPack::new(id, name, path);
                        self.add_shader(shader).ok();
                        added += 1;
                    }
                }
            }
        }
        added
    }
}

pub fn read_pack_format(zip_path: &Path) -> Result<u32, String> {
    use zip::ZipArchive;
    let file = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        if file.name() == "pack.mcmeta" {
            let mut content = String::new();
            file.read_to_string(&mut content).map_err(|e| e.to_string())?;
            let value: serde_json::Value = serde_json::from_str(&content).map_err(|e| e.to_string())?;
            if let Some(format) = value["pack"]["pack_format"].as_u64() {
                return Ok(format as u32);
            }
        }
    }
    Err("pack.mcmeta not found or invalid".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_pack_validation() {
        assert!(ResourcePack::validate_id("mypack"));
        assert!(ResourcePack::validate_id("my-pack_1"));
        assert!(!ResourcePack::validate_id(""));
        assert!(!ResourcePack::validate_id("a".repeat(33)));
    }

    #[test]
    fn shader_pack_validation() {
        assert!(ShaderPack::validate_id("myshader"));
        assert!(ShaderPack::validate_id("my-shader_1"));
        assert!(!ShaderPack::validate_id(""));
    }

    #[test]
    fn manager_crud() {
        let dir = std::env::temp_dir().join(format!("horizon-rp-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let mut mgr = ResourcePackManager::load(&dir);
        assert_eq!(mgr.packs().len(), 0);

        let pack = ResourcePack::new("p1".into(), "Pack 1".into(), PathBuf::from("/fake/path.zip"));
        mgr.add_pack(pack).unwrap();
        assert_eq!(mgr.packs().len(), 1);

        mgr.toggle_pack("p1").unwrap();
        assert!(mgr.get_pack("p1").unwrap().enabled);

        mgr.remove_pack("p1").unwrap();
        assert_eq!(mgr.packs().len(), 0);

        let _ = fs::remove_dir_all(&dir);
    }
}