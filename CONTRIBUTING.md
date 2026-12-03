# Contributing to Horizon Offline

Thank you for your interest in contributing! This document provides guidelines for contributing to the project.

## 🚀 Quick Start

### Prerequisites
- **Rust 1.86+** (MSVC toolchain on Windows)
- **Windows 10/11 x64** (primary target)
- **PowerShell 5.1+** (for build script)
- **Git** for version control

### Setup
```bash
# Clone repository
git clone https://github.com/ninokiru/Bytw-mine.git
cd Bytw-mine

# Install Rust toolchain (if not installed)
rustup install stable
rustup default stable
rustup component add rustfmt clippy

# Build
.\Build.ps1

# Run tests
cargo test --all-features

# Run binary
.\horizon-offline.exe
```

## 📋 Development Workflow

### 1. Create a Branch
```bash
git checkout -b feature/your-feature-name
# or
git checkout -b fix/your-bug-fix
```

### 2. Make Changes
- Write code following the style guide
- Add tests for new functionality
- Update documentation as needed

### 3. Verify Changes
```bash
# Format check
cargo fmt --all --check

# Linting
cargo clippy --all-targets --all-features -- -D warnings

# Tests
cargo test --all-features

# Build
cargo build --release --locked
```

### 4. Commit & Push
```bash
git add .
git commit -m "feat: add amazing feature"
# or
git commit -m "fix: resolve crash when loading profiles"

git push origin your-branch-name
```

### 5. Create Pull Request
- Fill out the PR template
- Link related issues
- Request review from maintainers

## 🎨 Code Style

### Rust Style Guide
- Follow standard Rust conventions (rustfmt default)
- Max line width: 100 characters
- Use `cargo fmt` before committing
- Run `cargo clippy` - zero warnings required

### Naming Conventions
| Type | Convention |
|------|------------|
| Modules | `snake_case` |
| Structs/Enums | `PascalCase` |
| Functions/Variables | `snake_case` |
| Constants | `SCREAMING_SNAKE_CASE` |
| Types/Traits | `PascalCase` |
| Macros | `snake_case!` |

### Documentation
- Document public APIs with `///` comments
- Include examples for complex functions
- Update README for user-facing changes
- Keep comments in English (or Vietnamese with English translation)

### Error Handling
- Use `Result<T, String>` for fallible operations
- Provide meaningful error messages in English
- Use `?` operator for error propagation
- Avoid `unwrap()`/`expect()` in production code

## 🧪 Testing

### Test Structure
```rust
#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_feature_works() {
        // Arrange
        // Act
        // Assert
    }
}
```

### Test Categories
1. **Unit tests** - In `#[cfg(test)]` modules alongside code
2. **Integration tests** - In `tests/` directory (if needed)
3. **Manual tests** - Document in PR description

### Running Tests
```bash
# All tests
cargo test --all-features

# Specific module
cargo test --locked profiles::tests
cargo test --locked performance::tests

# With output
cargo test --all-features -- --nocapture
```

## 🏗️ Architecture Overview

### Module Structure
```
src/
├── main.rs              # Entry point, menus, orchestration
├── updater.rs           # GitHub updates, signature verification
├── profiles.rs          # Multi-profile, world backups
├── servers.rs           # Server browser
├── modloader.rs         # Fabric/Forge/Quilt/NeoForge detection
├── resourcepack.rs      # Resource/Shader pack manager
├── performance.rs       # JVM args, RAM, GC, optimizer
├── ux.rs                # i18n, themes, log viewer, plugins
├── incremental.rs       # File patching, journaling
├── minecraft_settings.rs # options.txt import
└── ui.rs                # Terminal UI, progress bars
```

### Key Patterns
- **Configuration**: JSON files beside executable (`horizon-rust.json`, `profiles.json`, `performance.json`, etc.)
- **State**: Immutable where possible, `Arc<Mutex<>>` for shared mutable state
- **Async**: Minimal - use `std::thread` for blocking I/O
- **Error handling**: `Result<T, String>` throughout

## 🌐 Internationalization (i18n)

### Supported Languages
- **English** (default) - `Language::English`
- **Vietnamese** - `Language::Vietnamese`

### Adding Translations
1. Add key to `Translations::english_strings()`
2. Add Vietnamese translation to `Translations::vietnamese_strings()`
3. Use `translations.t("key")` in UI code

## 🔧 Configuration System

### Config Files (auto-generated)
| File | Purpose |
|------|---------|
| `horizon-rust.json` | Nickname, Minecraft dir, launch paths |
| `profiles.json` | Multi-profile data |
| `current-profile.txt` | Active profile ID |
| `performance.json` | JVM args, RAM, GC settings |
| `ux-config.json` | Language, theme, animations |
| `servers.json` | Server list |
| `resourcepacks.json` | Resource/shader packs |

### Adding New Config
1. Create struct with `Serialize`, `Deserialize`, `Default`
2. Add `load()` and `save()` methods
3. Integrate into `run()` function

## 📦 Dependencies

### Adding Dependencies
1. Check license compatibility (MIT/Apache-2.0 preferred)
2. Prefer pure Rust crates
3. Minimize dependency count
4. Update `Cargo.toml` with version and features
5. Document why in PR

### Current Key Dependencies
| Crate | Purpose | License |
|-------|---------|---------|
| `serde` + `serde_json` | Serialization | MIT/Apache-2.0 |
| `ureq` | HTTP client | MIT/Apache-2.0 |
| `ring` | Crypto (Ed25519, SHA256) | MIT/Apache-2.0 |
| `base64` | Base64 encoding | MIT/Apache-2.0 |
| `zip` | Archive handling | MIT/Apache-2.0 |
| `self-replace` | Self-update | MIT/Apache-2.0 |
| `chrono` | Date/time | MIT/Apache-2.0 |

## 🚀 Release Process

See [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md) for detailed steps.

### Versioning
- Semantic Versioning: `MAJOR.MINOR.PATCH`
- Format: `v0.8.0`, `v0.8.1`, `v1.0.0`

### Release Triggers
- Push tag `v*` to main branch
- GitHub Actions builds, tests, creates release

## 📞 Getting Help

- **Issues**: [GitHub Issues](https://github.com/ninokiru/Bytw-mine/issues)
- **Discussions**: [GitHub Discussions](https://github.com/ninokiru/Bytw-mine/discussions)
- **Security**: Email security@yourdomain.com (private)

## 📜 License

By contributing, you agree that your contributions will be licensed under the **MIT License** (same as the project).

---

**Thank you for contributing to Horizon Offline!** 🎮✨