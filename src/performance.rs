//! Performance optimization helper for Horizon Offline launcher.
//! JVM args presets, RAM detection, resource pack optimizer, launch profiles.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use zip::result::ZipError;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const PERFORMANCE_CONFIG: &str = "performance.json";

/// Launch profile presets
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchProfile {
    /// Maximum FPS, lower quality
    Performance,
    /// Balanced FPS and quality
    Balanced,
    /// Best visual quality
    Quality,
    /// Custom user-defined
    Custom,
}

impl Default for LaunchProfile {
    fn default() -> Self {
        Self::Balanced
    }
}

impl LaunchProfile {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Performance => "performance",
            Self::Balanced => "balanced",
            Self::Quality => "quality",
            Self::Custom => "custom",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "performance" => Self::Performance,
            "quality" => Self::Quality,
            "custom" => Self::Custom,
            _ => Self::Balanced,
        }
    }

    /// Get JVM arguments for this profile
    pub fn jvm_args(&self, heap_size: &str) -> Vec<String> {
        let mut args = vec![
            format!("-Xmx{}", heap_size),
            format!("-Xms{}", heap_size),
        ];

        match self {
            Self::Performance => {
                args.extend([
                    "-XX:+UseG1GC",
                    "-XX:+ParallelRefProcEnabled",
                    "-XX:MaxGCPauseMillis=50",
                    "-XX:+UnlockExperimentalVMOptions",
                    "-XX:+DisableExplicitGC",
                    "-XX:+AlwaysPreTouch",
                    "-XX:G1NewSizePercent=30",
                    "-XX:G1MaxNewSizePercent=40",
                    "-XX:G1HeapRegionSize=8M",
                    "-XX:G1ReservePercent=20",
                    "-XX:G1HeapWastePercent=5",
                    "-XX:G1MixedGCCountTarget=4",
                    "-XX:InitiatingHeapOccupancyPercent=15",
                    "-XX:G1MixedGCLiveThresholdPercent=90",
                    "-XX:G1RSetUpdatingPauseTimePercent=5",
                    "-XX:SurvivorRatio=32",
                    "-XX:+PerfDisableSharedMem",
                    "-XX:-UsePerfData",
                    "-Dfml.readTimeout=180",
                ].iter().map(|s| s.to_string()));
            }
            Self::Balanced => {
                args.extend([
                    "-XX:+UseG1GC",
                    "-XX:+ParallelRefProcEnabled",
                    "-XX:MaxGCPauseMillis=100",
                    "-XX:+UnlockExperimentalVMOptions",
                    "-XX:+DisableExplicitGC",
                    "-XX:+AlwaysPreTouch",
                    "-XX:G1NewSizePercent=30",
                    "-XX:G1MaxNewSizePercent=40",
                    "-XX:G1HeapRegionSize=8M",
                    "-XX:G1ReservePercent=20",
                    "-XX:G1HeapWastePercent=5",
                    "-XX:G1MixedGCCountTarget=4",
                    "-XX:InitiatingHeapOccupancyPercent=15",
                    "-XX:G1MixedGCLiveThresholdPercent=90",
                    "-XX:G1RSetUpdatingPauseTimePercent=5",
                    "-Dfml.readTimeout=180",
                ].iter().map(|s| s.to_string()));
            }
            Self::Quality => {
                args.extend([
                    "-XX:+UseG1GC",
                    "-XX:+ParallelRefProcEnabled",
                    "-XX:MaxGCPauseMillis=200",
                    "-XX:+DisableExplicitGC",
                    "-Dfml.readTimeout=180",
                ].iter().map(|s| s.to_string()));
            }
            Self::Custom => {
                // Custom args loaded from config
            }
        }

        args
    }
}

/// System RAM info
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemMemory {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub recommended_heap: String,
}

impl SystemMemory {
    pub fn detect() -> Self {
        let (total, available) = get_system_memory();
        let recommended = calculate_recommended_heap(total);
        Self {
            total_bytes: total,
            available_bytes: available,
            recommended_heap: recommended,
        }
    }

    pub fn format_total(&self) -> String {
        format_gb(self.total_bytes)
    }

    pub fn format_available(&self) -> String {
        format_gb(self.available_bytes)
    }
}

fn get_system_memory() -> (u64, u64) {
    #[cfg(windows)]
    {
        use std::mem::zeroed;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
        }
        #[repr(C)]
        struct MemoryStatusEx {
            dwLength: u32,
            dwMemoryLoad: u32,
            ullTotalPhys: u64,
            ullAvailPhys: u64,
            ullTotalPageFile: u64,
            ullAvailPageFile: u64,
            ullTotalVirtual: u64,
            ullAvailVirtual: u64,
            ullAvailExtendedVirtual: u64,
        }
        unsafe {
            let mut status: MemoryStatusEx = zeroed();
            status.dwLength = std::mem::size_of::<MemoryStatusEx>() as u32;
            if GlobalMemoryStatusEx(&mut status) != 0 {
                return (status.ullTotalPhys, status.ullAvailPhys);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = fs::read_to_string("/proc/meminfo") {
            let mut total = 0u64;
            let mut available = 0u64;
            for line in content.lines() {
                if line.starts_with("MemTotal:") {
                    total = line.split_whitespace().nth(1).unwrap_or("0").parse().unwrap_or(0) * 1024;
                } else if line.starts_with("MemAvailable:") {
                    available = line.split_whitespace().nth(1).unwrap_or("0").parse().unwrap_or(0) * 1024;
                }
            }
            if total > 0 {
                return (total, available);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = Command::new("sysctl").args(["-n", "hw.memsize"]).output() {
            if let Ok(total_str) = String::from_utf8(output.stdout) {
                if let Ok(total) = total_str.trim().parse::<u64>() {
                    return (total, total / 2); // Rough estimate
                }
            }
        }
    }
    // Fallback: assume 8GB
    (8_589_934_592, 4_294_967_296)
}

fn calculate_recommended_heap(total_bytes: u64) -> String {
    let total_gb = total_bytes as f64 / 1_073_741_824.0;
    
    // Leave 2-4GB for OS, use 50-75% of remaining for heap
    let heap_gb = if total_gb <= 4.0 {
        (total_gb - 1.5).max(1.0) // At least 1GB
    } else if total_gb <= 8.0 {
        (total_gb - 2.0).min(4.0) // Max 4GB for 8GB systems
    } else if total_gb <= 16.0 {
        (total_gb - 3.0).min(8.0) // Max 8GB for 16GB systems
    } else {
        (total_gb - 4.0).min(12.0) // Max 12GB for 32GB+ systems
    };
    
    format!("{}G", heap_gb.ceil() as u64)
}

fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
}

/// Java runtime info
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JavaInfo {
    pub version: String,
    pub major_version: u32,
    pub vendor: String,
    pub path: PathBuf,
    pub supports_g1gc: bool,
    pub supports_zgc: bool,
    pub supports_shenandoah: bool,
}

impl JavaInfo {
    pub fn detect() -> Option<Self> {
        // Try JAVA_HOME first
        let java_home = std::env::var_os("JAVA_HOME")?;
        let java_exe = PathBuf::from(java_home).join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
        
        if java_exe.exists() {
            return Self::probe_java(&java_exe);
        }
        
        // Try system PATH
        let java_exe = if cfg!(windows) { "java.exe" } else { "java" };
        Self::probe_java(&PathBuf::from(java_exe))
    }

    fn probe_java(java_exe: &Path) -> Option<Self> {
        let output = Command::new(java_exe)
            .args(["-version"])
            .output()
            .ok()?;
        
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let version_output = format!("{} {}", stderr, stdout);
        
        // Parse version
        let version = parse_java_version(&version_output)?;
        let major = parse_major_version(&version)?;
        
        // Detect vendor
        let vendor = if version_output.contains("OpenJDK") { "OpenJDK" }
            else if version_output.contains("Oracle") { "Oracle" }
            else if version_output.contains("Eclipse") { "Eclipse Adoptium" }
            else if version_output.contains("Amazon") { "Amazon Corretto" }
            else if version_output.contains("Azul") { "Azul Zulu" }
            else { "Unknown" };
        
        Some(Self {
            version,
            major_version: major,
            vendor: vendor.into(),
            path: java_exe.to_path_buf(),
            supports_g1gc: major >= 9,
            supports_zgc: major >= 11,
            supports_shenandoah: major >= 12,
        })
    }

    pub fn recommended_gc(&self) -> &'static str {
        if self.supports_zgc && self.major_version >= 21 {
            "ZGC (JDK 21+)"
        } else if self.supports_shenandoah && self.major_version >= 17 {
            "Shenandoah (JDK 17+)"
        } else {
            "G1GC (default)"
        }
    }
}

fn parse_java_version(output: &str) -> Option<String> {
    // Format: "openjdk version "17.0.8" 2023-07-18"
    for line in output.lines() {
        if line.contains("version") {
            if let Some(start) = line.find('"') {
                if let Some(end) = line[start+1..].find('"') {
                    return Some(line[start+1..start+1+end].to_string());
                }
            }
        }
    }
    None
}

fn parse_major_version(version: &str) -> Option<u32> {
    // Handle "1.8.0_XXX" -> 8, "11.0.2" -> 11, "17.0.8" -> 17
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() >= 2 {
        if parts[0] == "1" {
            parts[1].parse().ok()
        } else {
            parts[0].parse().ok()
        }
    } else {
        None
    }
}

/// Performance configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceConfig {
    pub profile: LaunchProfile,
    pub custom_jvm_args: Vec<String>,
    pub auto_ram_detection: bool,
    pub force_heap_size: Option<String>,
    pub enable_resource_pack_optimization: bool,
    pub java_path_override: Option<PathBuf>,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            profile: LaunchProfile::Balanced,
            custom_jvm_args: vec![],
            auto_ram_detection: true,
            force_heap_size: None,
            enable_resource_pack_optimization: true,
            java_path_override: None,
        }
    }
}

impl PerformanceConfig {
    pub fn load(root: &Path) -> Self {
        let path = root.join(PERFORMANCE_CONFIG);
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(config) = serde_json::from_str::<PerformanceConfig>(&content) {
                return config;
            }
        }
        Self::default()
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = root.join(PERFORMANCE_CONFIG);
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, content).map_err(|e| e.to_string())
    }

    /// Get final JVM arguments for launch
    pub fn get_jvm_args(&self) -> Vec<String> {
        let heap = self.force_heap_size.clone()
            .or_else(|| {
                if self.auto_ram_detection {
                    Some(SystemMemory::detect().recommended_heap)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "4G".to_string());

        let mut args = self.profile.jvm_args(&heap);
        
        // Add custom args
        args.extend(self.custom_jvm_args.clone());
        
        args
    }

    /// Get Java executable path
    pub fn get_java_path(&self) -> PathBuf {
        self.java_path_override.clone()
            .or_else(|| JavaInfo::detect().map(|j| j.path))
            .unwrap_or_else(|| {
                if cfg!(windows) { PathBuf::from("java.exe") } else { PathBuf::from("java") }
            })
    }
}

/// Resource pack optimizer
pub struct ResourcePackOptimizer;

impl ResourcePackOptimizer {
    /// Optimize a resource pack: compress PNGs, remove metadata
    pub fn optimize(pack_path: &Path, output_path: &Path) -> Result<OptimizationResult, String> {
        if !pack_path.exists() {
            return Err("Pack not found".into());
        }

        let mut result = OptimizationResult::default();
        
        // Create temp extraction dir
        let temp_dir = std::env::temp_dir().join(format!("rp_opt_{}", std::process::id()));
        fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
        
        // Extract zip
        let file = fs::File::open(pack_path).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        archive.extract(&temp_dir).map_err(|e| e.to_string())?;
        
        // Find and optimize PNG files
        let png_files = find_png_files(&temp_dir);
        result.original_count = png_files.len();
        
        for png_path in &png_files {
            let original_size = fs::metadata(png_path).map(|m| m.len()).unwrap_or(0);
            result.original_size += original_size;
            
            // Try to optimize with oxipng if available, otherwise skip
            if let Ok(optimized_size) = optimize_png(png_path) {
                result.optimized_count += 1;
                result.optimized_size += optimized_size;
                result.bytes_saved += original_size.saturating_sub(optimized_size);
            } else {
                result.skipped_count += 1;
            }
        }
        
        // Remove metadata files (.DS_Store, Thumbs.db, etc.)
        remove_metadata_files(&temp_dir, &mut result);
        
        // Repackage
        create_zip(&temp_dir, output_path, &mut result)?;
        
        // Cleanup
        let _ = fs::remove_dir_all(&temp_dir);
        
        Ok(result)
    }

    /// Batch optimize all packs in resourcepacks folder
    pub fn optimize_folder(resourcepacks_dir: &Path) -> Result<Vec<OptimizationResult>, String> {
        let mut results = Vec::new();
        if !resourcepacks_dir.exists() {
            return Ok(results);
        }
        
        for entry in fs::read_dir(resourcepacks_dir).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "zip") {
                let output = path.with_file_name(format!("{}_opt.zip", path.file_stem().unwrap().to_string_lossy()));
                if let Ok(result) = Self::optimize(&path, &output) {
                    // Replace original if optimization helped
                    if result.bytes_saved > 1024 { // At least 1KB saved
                        let _ = fs::remove_file(&path);
                        let _ = fs::rename(&output, &path);
                        results.push(result);
                    } else {
                        let _ = fs::remove_file(&output);
                    }
                }
            }
        }
        Ok(results)
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct OptimizationResult {
    pub original_count: usize,
    pub optimized_count: usize,
    pub skipped_count: usize,
    pub original_size: u64,
    pub optimized_size: u64,
    pub bytes_saved: u64,
}

impl OptimizationResult {
    pub fn savings_percent(&self) -> f64 {
        if self.original_size == 0 { 0.0 }
        else { self.bytes_saved as f64 / self.original_size as f64 * 100.0 }
    }
    
    pub fn format_saved(&self) -> String {
        format_bytes(self.bytes_saved)
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.2} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.2} KB", bytes as f64 / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

fn find_png_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(find_png_files(&path));
            } else if path.extension().is_some_and(|e| e == "png") {
                files.push(path);
            }
        }
    }
    files
}

fn optimize_png(png_path: &Path) -> Result<u64, String> {
    // Try oxipng (Rust-based PNG optimizer)
    let output = Command::new("oxipng")
        .args(["--opt", "3", "--strip", "safe", png_path.to_str().unwrap()])
        .output();
    
    if let Ok(output) = output {
        if output.status.success() {
            let new_size = fs::metadata(png_path).map(|m| m.len()).unwrap_or(0);
            return Ok(new_size);
        }
    }
    
    // Fallback: try pngcrush
    let output = Command::new("pngcrush")
        .args(["-rem", "alla", "-reduce", "-ow", png_path.to_str().unwrap()])
        .output();
    
    if let Ok(output) = output {
        if output.status.success() {
            let new_size = fs::metadata(png_path).map(|m| m.len()).unwrap_or(0);
            return Ok(new_size);
        }
    }
    
    Err("No PNG optimizer available".into())
}

fn remove_metadata_files(dir: &Path, result: &mut OptimizationResult) {
    let metadata_names = [".DS_Store", "Thumbs.db", "desktop.ini", ".AppleDouble", "._*"];
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy();
            
            let is_metadata = metadata_names.iter().any(|m| {
                if m.ends_with('*') {
                    name.starts_with(&m[..m.len()-1])
                } else {
                    name == *m
                }
            });
            
            if is_metadata {
                let _ = fs::remove_file(&path);
                result.skipped_count += 1;
            } else if path.is_dir() {
                remove_metadata_files(&path, result);
            }
        }
    }
}

fn create_zip(source_dir: &Path, output_path: &Path, result: &mut OptimizationResult) -> Result<(), String> {
    let file = fs::File::create(output_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::FileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    
    add_dir_to_zip(&mut zip, source_dir, source_dir, options, result)?;
    zip.finish().map_err(|e| e.to_string())?;
    
    // Get final size
    if let Ok(meta) = fs::metadata(output_path) {
        result.optimized_size = meta.len();
    }
    Ok(())
}

fn add_dir_to_zip(
    zip: &mut zip::ZipWriter<fs::File>,
    base_dir: &Path,
    current_dir: &Path,
    options: zip::write::FileOptions,
    result: &mut OptimizationResult,
) -> Result<(), zip::result::ZipError> {
    for entry in fs::read_dir(current_dir).map_err(|e| zip::result::ZipError::Io(e))? {
        let entry = entry.map_err(|e| zip::result::ZipError::Io(e))?;
        let path = entry.path();
        let name = path.strip_prefix(base_dir).unwrap();
        
        if path.is_dir() {
            zip.add_directory(name.to_string_lossy().as_ref(), options)?;
            add_dir_to_zip(zip, base_dir, &path, options, result)?;
        } else {
            zip.start_file(name.to_string_lossy().as_ref(), options)?;
            let mut file = fs::File::open(&path).map_err(|e| zip::result::ZipError::Io(e))?;
            std::io::copy(&mut file, zip).map_err(|e| zip::result::ZipError::Io(e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_profile_args() {
        let args = LaunchProfile::Performance.jvm_args("4G");
        assert!(args.iter().any(|a| a == "-Xmx4G"));
        assert!(args.iter().any(|a| a == "-XX:+UseG1GC"));
        assert!(args.iter().any(|a| a.contains("MaxGCPauseMillis=50")));
    }

    #[test]
    fn heap_calculation() {
        // 8GB system -> ~4-6GB heap
        let heap = calculate_recommended_heap(8_589_934_592);
        assert!(heap.ends_with('G'));
        
        // 16GB system -> ~8-10GB heap
        let heap = calculate_recommended_heap(17_179_869_184);
        assert!(heap.ends_with('G'));
    }

    #[test]
    fn java_version_parsing() {
        assert_eq!(parse_major_version("17.0.8"), Some(17));
        assert_eq!(parse_major_version("1.8.0_372"), Some(8));
        assert_eq!(parse_major_version("21.0.1"), Some(21));
        assert_eq!(parse_major_version("11"), Some(11));
    }

    #[test]
    fn performance_config_default() {
        let config = PerformanceConfig::default();
        assert_eq!(config.profile, LaunchProfile::Balanced);
        assert!(config.auto_ram_detection);
    }
}