# Release Checklist for Horizon Offline

## Pre-Release

### Code Quality
- [ ] All tests pass: `cargo test --all-features`
- [ ] No clippy warnings: `cargo clippy --all-targets --all-features -- -D warnings`
- [ ] Code formatted: `cargo fmt --all --check`
- [ ] No security vulnerabilities: `cargo audit`
- [ ] Dependencies up to date: `cargo outdated --depth 1`

### Version & Metadata
- [ ] Version bumped in `Cargo.toml`
- [ ] `CHANGELOG.md` updated with release notes
- [ ] `README.md` updated if needed
- [ ] License headers present in source files

### Build Verification
- [ ] Clean build: `cargo clean && cargo build --release --locked`
- [ ] Binary runs: `./target/release/horizon-offline.exe --version`
- [ ] Binary runs: `./target/release/horizon-offline.exe --help`
- [ ] Binary runs: `./target/release/horizon-offline.exe --updates-check`
- [ ] All menu options accessible in terminal

### Feature Testing
- [ ] Profile management (create, switch, delete)
- [ ] World backup & restore
- [ ] Server browser (add, ping, favorite, delete)
- [ ] Mod loader detection (Fabric/Forge/Quilt/NeoForge)
- [ ] Resource pack & shader pack manager
- [ ] Performance profiles (Performance/Balanced/Quality/Custom)
- [ ] JVM args custom configuration
- [ ] Auto RAM detection
- [ ] Java path override
- [ ] Resource pack optimization
- [ ] UX settings (language, theme, animations, log viewer)
- [ ] Plugin system manifest
- [ ] i18n: English & Vietnamese

### Cross-Platform (if applicable)
- [ ] Windows x64 build verified
- [ ] PowerShell script compatibility

### Documentation
- [ ] Release notes written
- [ ] README.md reflects new features
- [ ] Help text (`--help`) accurate

## Release Process

### 1. Create Release Tag
```bash
# Update version in Cargo.toml first
git add Cargo.toml CHANGELOG.md
git commit -m "chore(release): v0.x.x"
git tag -a v0.x.x -m "Release v0.x.x"
git push origin main --tags
```

### 2. GitHub Actions Release Workflow
- Workflow automatically triggers on tag push
- Builds Windows x64 binary
- Runs all tests
- Creates zip artifact
- Creates GitHub Release with changelog

### 3. Verify Release
- [ ] Download release artifact
- [ ] Extract and test on clean Windows machine
- [ ] Verify horizon-launcher.exe detection works
- [ ] Test first-run resource preparation

### 4. Post-Release
- [ ] Announce in Discord/community
- [ ] Update website/download links (if any)
- [ ] Close related issues/milestones
- [ ] Start next version development branch

## Version Scheme
- **MAJOR**: Breaking changes, major architecture shifts
- **MINOR**: New features, significant improvements
- **PATCH**: Bug fixes, small improvements, dependency updates

Format: `v{MAJOR}.{MINOR}.{PATCH}` (e.g., `v0.8.1`)

## Rollback Procedure
If critical issue found post-release:
1. Create hotfix branch from release tag
2. Fix issue
3. Bump PATCH version
4. Re-run release workflow
4. Mark previous release as "Pre-release" on GitHub

## Emergency Hotfix
For critical security/stability issues:
1. `git checkout v0.x.x` (release tag)
2. Create `hotfix/description` branch
3. Apply minimal fix
4. Test thoroughly
5. Tag as `v0.x.(x+1)`
6. Deploy immediately