//! Multi-profile management for Horizon Offline.
//! Each profile stores nickname, Minecraft directory, and game settings.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zip::result::ZipError;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const PROFILES_FILE: &str = "profiles.json";
const CURRENT_PROFILE_FILE: &str = "current-profile.txt";

/// A single player profile
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Profile {
    /// Profile ID (unique, used for folder names)
    pub id: String,
    /// Display name
    pub name: String,
    /// Minecraft installation directory
    pub minecraft_dir: Option<String>,
    /// Last used timestamp
    pub last_used: Option<u64>,
}

impl Profile {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            minecraft_dir: None,
            last_used: None,
        }
    }

    pub fn validate_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 32
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    pub fn validate_name(name: &str) -> bool {
        (1..=32).contains(&name.len())
    }
}

/// All profiles container
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Profiles {
    profiles: Vec<Profile>,
    #[serde(skip)]
    current_id: Option<String>,
}

impl Profiles {
    pub fn load(root: &Path) -> Self {
        let mut profiles = Self::default();

        // Load profiles list
        let profiles_path = root.join(PROFILES_FILE);
        if let Ok(content) = fs::read_to_string(&profiles_path) {
            if let Ok(loaded) = serde_json::from_str::<Profiles>(&content) {
                profiles.profiles = loaded.profiles;
            }
        }

        // Load current profile
        let current_path = root.join(CURRENT_PROFILE_FILE);
        if let Ok(id) = fs::read_to_string(&current_path) {
            let id = id.trim().to_string();
            if profiles.profiles.iter().any(|p| p.id == id) {
                profiles.current_id = Some(id);
            }
        }

        // Auto-create default profile if none exist
        if profiles.profiles.is_empty() {
            let default = Profile::new("default".into(), "Player".into());
            profiles.profiles.push(default.clone());
            profiles.current_id = Some("default".into());
            let _ = profiles.save(root);
        }

        profiles
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        // Save profiles
        let profiles_path = root.join(PROFILES_FILE);
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&profiles_path, content).map_err(|e| e.to_string())?;

        // Save current profile
        if let Some(id) = &self.current_id {
            let current_path = root.join(CURRENT_PROFILE_FILE);
            fs::write(current_path, id).map_err(|e| e.to_string())?;
        }

        Ok(())
    }

    pub fn get_current(&self) -> Option<&Profile> {
        self.current_id.as_ref().and_then(|id| self.profiles.iter().find(|p| p.id == *id))
    }

    pub fn get_current_mut(&mut self) -> Option<&mut Profile> {
        let id = self.current_id.clone()?;
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    pub fn set_current(&mut self, id: &str) -> Result<(), String> {
        if !self.profiles.iter().any(|p| p.id == id) {
            return Err(format!("Profile '{}' not found", id));
        }
        self.current_id = Some(id.to_string());
        Ok(())
    }

    pub fn list(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn add(&mut self, profile: Profile) -> Result<(), String> {
        if !Profile::validate_id(&profile.id) {
            return Err("Invalid profile ID: only alphanumeric, -, _ allowed (max 32 chars)".into());
        }
        if !Profile::validate_name(&profile.name) {
            return Err("Invalid profile name: 1-32 characters".into());
        }
        if self.profiles.iter().any(|p| p.id == profile.id) {
            return Err(format!("Profile '{}' already exists", profile.id));
        }
        self.profiles.push(profile);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        if self.profiles.len() <= 1 {
            return Err("Cannot remove the last profile".into());
        }
        let idx = self.profiles.iter().position(|p| p.id == id).ok_or("Profile not found")?;
        self.profiles.remove(idx);
        // If we removed current, switch to first
        if self.current_id.as_deref() == Some(id) {
            self.current_id = self.profiles.first().map(|p| p.id.clone());
        }
        Ok(())
    }

    pub fn update_last_used(&mut self, id: &str) {
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.last_used = Some(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
            );
        }
    }
}

/// Convert Profile to Settings-compatible data
pub fn profile_to_settings(profile: &Profile, root: &Path) -> (String, Option<String>) {
    // Profile data is stored in profiles.json, but we also maintain
    // horizon-rust.json for backward compatibility with the game client
    let mut settings_path = root.join("horizon-rust.json");
    // We'll create a minimal settings file that the game can read
    (profile.name.clone(), profile.minecraft_dir.clone())
}

/// Backup world saves before client update
pub fn backup_worlds(home: &Path, profile_id: &str) -> Result<PathBuf, String> {
    let saves_dir = home.join("saves");
    if !saves_dir.exists() {
        return Err("No saves directory found".into());
    }

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let backup_dir = home.join("backups");
    fs::create_dir_all(&backup_dir).map_err(|e| e.to_string())?;

    let backup_name = format!("worlds-{}-{}.zip", profile_id, timestamp);
    let backup_path = backup_dir.join(&backup_name);

    // Create zip archive of saves
    let file = fs::File::create(&backup_path).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o755);

    add_dir_to_zip(&mut zip, &saves_dir, &saves_dir, options).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;

    Ok(backup_path)
}

fn add_dir_to_zip(
    zip: &mut ZipWriter<fs::File>,
    base_dir: &Path,
    current_dir: &Path,
    options: FileOptions,
) -> Result<(), ZipError> {
    for entry in fs::read_dir(current_dir).map_err(|e| ZipError::Io(e))? {
        let entry = entry.map_err(|e| ZipError::Io(e))?;
        let path = entry.path();
        let name = path.strip_prefix(base_dir).unwrap();

        if path.is_dir() {
            zip.add_directory(name.to_string_lossy().as_ref(), options)?;
            add_dir_to_zip(zip, base_dir, &path, options)?;
        } else {
            zip.start_file(name.to_string_lossy().as_ref(), options)?;
            let mut file = fs::File::open(&path).map_err(|e| ZipError::Io(e))?;
            std::io::copy(&mut file, zip).map_err(|e| ZipError::Io(e))?;
        }
    }
    Ok(())
}

/// List available world backups
pub fn list_backups(home: &Path) -> Vec<PathBuf> {
    let backup_dir = home.join("backups");
    if !backup_dir.exists() {
        return Vec::new();
    }
    fs::read_dir(backup_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "zip"))
        .collect()
}

/// Restore world from backup
pub fn restore_world(home: &Path, backup_path: &Path) -> Result<(), String> {
    let saves_dir = home.join("saves");
    if saves_dir.exists() {
        fs::remove_dir_all(&saves_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&saves_dir).map_err(|e| e.to_string())?;

    let file = fs::File::open(backup_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    archive.extract(&saves_dir).map_err(|e| e.to_string())?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_validation() {
        assert!(Profile::validate_id("default"));
        assert!(Profile::validate_id("my-profile_1"));
        assert!(!Profile::validate_id(""));
        assert!(!Profile::validate_id("a".repeat(33)));
        assert!(!Profile::validate_id("invalid@id"));

        assert!(Profile::validate_name("Player"));
        assert!(Profile::validate_name("A"));
        assert!(!Profile::validate_name(""));
        assert!(!Profile::validate_name(&"A".repeat(33)));
    }

    #[test]
    fn profiles_crud() {
        let dir = std::env::temp_dir().join(format!("horizon-profiles-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let mut profiles = Profiles::load(&dir);
        assert_eq!(profiles.list().len(), 1); // default profile

        let p = Profile::new("test".into(), "Test Player".into());
        profiles.add(p).unwrap();
        assert_eq!(profiles.list().len(), 2);

        profiles.set_current("test").unwrap();
        assert_eq!(profiles.get_current().unwrap().name, "Test Player");

        profiles.remove("test").unwrap();
        assert_eq!(profiles.list().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profiles_persist() {
        let dir = std::env::temp_dir().join(format!("horizon-profiles-persist-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let mut profiles = Profiles::load(&dir);
        profiles.add(Profile::new("p1".into(), "Player 1".into())).unwrap();
        profiles.set_current("p1").unwrap();
        profiles.save(&dir).unwrap();

        let loaded = Profiles::load(&dir);
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(loaded.get_current().unwrap().id, "p1");

        let _ = fs::remove_dir_all(&dir);
    }
}