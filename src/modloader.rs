//! Mod loader detection for Horizon Offline.
//! Detect Fabric, Forge, Quilt, NeoForge installations.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Supported mod loaders
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModLoaderType {
    Fabric,
    Forge,
    Quilt,
    NeoForge,
    Unknown,
}

impl ModLoaderType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fabric => "Fabric",
            Self::Forge => "Forge",
            Self::Quilt => "Quilt",
            Self::NeoForge => "NeoForge",
            Self::Unknown => "Unknown",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "fabric" => Self::Fabric,
            "forge" => Self::Forge,
            "quilt" => Self::Quilt,
            "neoforge" => Self::NeoForge,
            _ => Self::Unknown,
        }
    }
}

/// Detected mod loader instance
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModLoaderInstance {
    pub loader_type: ModLoaderType,
    pub version: String,           // e.g., "0.14.21" for Fabric, "47.1.0" for Forge
    pub mc_version: String,        // e.g., "1.20.1"
    pub installer_path: PathBuf,   // Path to installer jar
    pub profile_dir: PathBuf,      // Directory with profile.json
    pub game_dir: PathBuf,         // Minecraft game directory
}

impl ModLoaderInstance {
    pub fn id(&self) -> String {
        format!("{}-{}-{}", self.loader_type.as_str().to_lowercase(), self.mc_version, self.version)
    }

    pub fn display_name(&self) -> String {
        format!("{} {} for MC {}", self.loader_type.as_str(), self.version, self.mc_version)
    }
}

/// Scan for mod loaders in a Minecraft directory
pub fn scan_mod_loaders(mc_dir: &Path) -> Vec<ModLoaderInstance> {
    let mut instances = Vec::new();

    // Check versions folder for Fabric/Forge/Quilt/NeoForge profiles
    let versions_dir = mc_dir.join("versions");
    if !versions_dir.exists() {
        return instances;
    }

    if let Ok(entries) = fs::read_dir(&versions_dir) {
        for entry in entries.flatten() {
            let version_dir = entry.path();
            if !version_dir.is_dir() {
                continue;
            }

            // Check for profile.json (Fabric/Quilt/NeoForge) or version.json (Forge)
            let profile_json = version_dir.join("profile.json");
            let version_json = version_dir.join(format!("{}.json", version_dir.file_name().unwrap().to_string_lossy()));

            if profile_json.exists() {
                if let Ok(instance) = parse_fabric_profile(&profile_json, &version_dir, mc_dir) {
                    instances.push(instance);
                }
            } else if version_json.exists() {
                if let Ok(instance) = parse_forge_version(&version_json, &version_dir, mc_dir) {
                    instances.push(instance);
                }
            }
        }
    }

    // Also check for installer jars in the root
    if let Ok(entries) = fs::read_dir(mc_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "jar") {
                let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
                if name.contains("fabric") && name.contains("installer") {
                    instances.push(ModLoaderInstance {
                        loader_type: ModLoaderType::Fabric,
                        version: extract_version_from_filename(&name, "fabric"),
                        mc_version: "unknown".into(),
                        installer_path: path.clone(),
                        profile_dir: mc_dir.to_path_buf(),
                        game_dir: mc_dir.to_path_buf(),
                    });
                } else if name.contains("forge") && name.contains("installer") {
                    instances.push(ModLoaderInstance {
                        loader_type: ModLoaderType::Forge,
                        version: extract_version_from_filename(&name, "forge"),
                        mc_version: "unknown".into(),
                        installer_path: path.clone(),
                        profile_dir: mc_dir.to_path_buf(),
                        game_dir: mc_dir.to_path_buf(),
                    });
                } else if name.contains("quilt") && name.contains("installer") {
                    instances.push(ModLoaderInstance {
                        loader_type: ModLoaderType::Quilt,
                        version: extract_version_from_filename(&name, "quilt"),
                        mc_version: "unknown".into(),
                        installer_path: path.clone(),
                        profile_dir: mc_dir.to_path_buf(),
                        game_dir: mc_dir.to_path_buf(),
                    });
                } else if name.contains("neoforge") && name.contains("installer") {
                    instances.push(ModLoaderInstance {
                        loader_type: ModLoaderType::NeoForge,
                        version: extract_version_from_filename(&name, "neoforge"),
                        mc_version: "unknown".into(),
                        installer_path: path.clone(),
                        profile_dir: mc_dir.to_path_buf(),
                        game_dir: mc_dir.to_path_buf(),
                    });
                }
            }
        }
    }

    instances
}

fn parse_fabric_profile(profile_json: &Path, version_dir: &Path, mc_dir: &Path) -> Result<ModLoaderInstance, String> {
    let content = fs::read_to_string(profile_json).map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&content).map_err(|e| e.to_string())?;

    let loader_type = if content.contains("quilt") {
        ModLoaderType::Quilt
    } else if content.contains("neoforge") {
        ModLoaderType::NeoForge
    } else {
        ModLoaderType::Fabric
    };

    let version = value["version"].as_str().unwrap_or("unknown").to_string();
    let mc_version = value["minecraft"].as_str().unwrap_or("unknown").to_string();

    Ok(ModLoaderInstance {
        loader_type,
        version,
        mc_version,
        installer_path: PathBuf::new(),
        profile_dir: version_dir.to_path_buf(),
        game_dir: mc_dir.to_path_buf(),
    })
}

fn parse_forge_version(version_json: &Path, version_dir: &Path, mc_dir: &Path) -> Result<ModLoaderInstance, String> {
    let content = fs::read_to_string(version_json).map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&content).map_err(|e| e.to_string())?;

    let version = value["id"].as_str()
        .or_else(|| value["forgeVersion"].as_str())
        .unwrap_or("unknown")
        .to_string();
    let mc_version = value["minecraftVersion"].as_str()
        .or_else(|| value["minecraft"].as_str())
        .unwrap_or("unknown")
        .to_string();

    Ok(ModLoaderInstance {
        loader_type: ModLoaderType::Forge,
        version,
        mc_version,
        installer_path: PathBuf::new(),
        profile_dir: version_dir.to_path_buf(),
        game_dir: mc_dir.to_path_buf(),
    })
}

fn extract_version_from_filename(filename: &str, loader: &str) -> String {
    // Try to extract version from filename like fabric-installer-0.14.21.jar
    let parts: Vec<&str> = filename.split('-').collect();
    for (i, part) in parts.iter().enumerate() {
        if part.contains(loader) && i + 1 < parts.len() {
            return parts[i + 1].trim_end_matches(".jar").to_string();
        }
    }
    "unknown".to_string()
}

/// Get all mod loader instances for a profile
pub fn get_profile_mod_loaders(profile: &crate::profiles::Profile) -> Vec<ModLoaderInstance> {
    if let Some(mc_dir) = &profile.minecraft_dir {
        scan_mod_loaders(Path::new(mc_dir))
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_loader_type_from_str() {
        assert_eq!(ModLoaderType::from_str("fabric"), ModLoaderType::Fabric);
        assert_eq!(ModLoaderType::from_str("FORGE"), ModLoaderType::Forge);
        assert_eq!(ModLoaderType::from_str("quilt"), ModLoaderType::Quilt);
        assert_eq!(ModLoaderType::from_str("neoforge"), ModLoaderType::NeoForge);
        assert_eq!(ModLoaderType::from_str("unknown"), ModLoaderType::Unknown);
    }

    #[test]
    fn extract_version() {
        assert_eq!(extract_version_from_filename("fabric-installer-0.14.21.jar", "fabric"), "0.14.21");
        assert_eq!(extract_version_from_filename("forge-1.20.1-47.1.0-installer.jar", "forge"), "1.20.1");
    }
}