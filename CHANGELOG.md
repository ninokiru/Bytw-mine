# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Phase 1: Enhanced update system with resume download, configurable timeouts, exponential backoff retry, detailed progress (speed, ETA, MB)
- Phase 2: Multi-profile system with world backup/restore, profile management menu
- Phase 3: Server browser (add/ping/favorite/copy IP), Mod loader detection (Fabric/Forge/Quilt/NeoForge), Resource/Shader pack manager
- Phase 4: Performance profiles (Performance/Balanced/Quality/Custom), JVM args presets, Auto RAM detection, Java detection, Resource pack optimizer (PNG compression)
- Phase 5: i18n (English/Vietnamese), Themes (Dark/Light/High Contrast), Animations toggle, Log viewer with filters, Plugin system manifest, Settings UI framework

### Changed
- Improved update reliability with resume capability
- Better error messages with context
- Enhanced terminal UI with themes and animations

### Fixed
- Download corruption handling
- Profile switching issues
- Memory leaks in progress tracking

## [0.0.1] - 2024-XX-XX

### Added
- Initial release of Horizon Offline v0.0.1
- Native Rust client launcher for Minecraft Java 26.3
- No Microsoft/Mojang sign-in required (cracked support)
- Multi-profile system with nickname, Minecraft folder, world backups
- Server browser with ping, favorites, copy IP to clipboard
- Mod loader detection: Fabric, Forge, Quilt, NeoForge
- Resource pack & Shader pack manager (enable/disable, priority, auto-scan)
- Performance profiles: Performance / Balanced / Quality / Custom
- JVM args presets with G1GC/ZGC/Shenandoah tuning
- Auto RAM detection & heap size calculation
- Java runtime detection (version, vendor, GC recommendations)
- Resource pack optimizer (PNG compression via oxipng/pngcrush)
- Multi-language: English & Tiếng Việt
- Themes: Dark / Light / High Contrast
- Animations toggle, compact mode, timestamps
- Log viewer with level/module filtering
- Plugin system foundation (manifest, permissions)
- Settings UI framework (Bool, String, Number, Enum, Action)
- GitHub Actions CI/CD (build, test, clippy, fmt, audit, CodeQL)
- Release automation (tag push → build → GitHub Release)
- Dependabot for dependency updates
- CodeQL static analysis
- Comprehensive .gitignore, .editorconfig, rustfmt.toml, clippy.toml
- Documentation: CONTRIBUTING.md, SECURITY.md, RELEASE_CHECKLIST.md

---

## Release Notes Template

### [Version] - YYYY-MM-DD

#### Added
- New features

#### Changed
- Improvements to existing functionality

#### Fixed
- Bug fixes

#### Removed
- Deprecated features removed

#### Security
- Security fixes

---

## Contributors

Thanks to all contributors who have helped improve Horizon Offline!