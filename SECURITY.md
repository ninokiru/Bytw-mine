# Security Policy

## 🔒 Supported Versions

| Version | Supported |
|---------|-----------|
| Latest release | ✅ |
| Previous minor | ⚠️ Security fixes only |
| Older | ❌ |

## 🚨 Reporting a Vulnerability

**Please do NOT report security vulnerabilities via public GitHub issues.**

### Private Disclosure
Email: **security@yourdomain.com** (or use GitHub Security Advisories)

Include:
- Description of the vulnerability
- Steps to reproduce
- Potential impact
- Suggested fix (if any)
- Your contact information

### Response Timeline
| Severity | Acknowledgment | Fix Target |
|----------|----------------|------------|
| Critical | 24 hours | 72 hours |
| High | 48 hours | 1 week |
| Medium | 1 week | 2 weeks |
| Low | 2 weeks | Next release |

## 🛡️ Security Measures

### Code Security
- **Signature verification**: All updates verified with Ed25519 (Horizon's public key)
- **Checksum validation**: SHA-256 for all downloads
- **URL validation**: Only GitHub release URLs allowed
- **No arbitrary code execution**: No eval, no dynamic code loading
- **Sandboxed updates**: Updates in isolated staging directory

### Network Security
- **HTTPS only**: All GitHub API calls use HTTPS
- **Certificate validation**: TLS certificate verification enabled
- **Timeout limits**: 5s connect, 15s read, 600s download
- **User-Agent**: Identifies as `Horizon-Offline/{version}`

### File System Security
- **Path traversal protection**: All paths validated with `relative_safe()`
- **Symlink protection**: Symlinks rejected in update paths
- **Protected directories**: `.local`, `saves`, `logs`, `screenshots`, `resourcepacks`, `shaderpacks`, `horizon-mods`, `horizon-rust.json` never modified by updater
- **Atomic updates**: Journal-based with rollback on failure
- **Exclusive locks**: Prevent concurrent updates

### Memory Safety
- **Rust memory safety**: No unsafe code in core logic
- **No buffer overflows**: Bounds checking enforced
- **No use-after-free**: Ownership model prevents
- **No data races**: Ownership + `Send`/`Sync` traits

### Dependency Security
- **Minimal dependencies**: ~10 direct dependencies
- **Cargo audit**: Automated in CI
- **Pinned versions**: `Cargo.lock` committed
- **License compatibility**: MIT/Apache-2.0 only

## 🔐 Cryptographic Details

### Update Verification
1. Download SHA256SUMS from GitHub release
2. Download SHA256SUMS.sig (Ed25519 signature)
3. Verify signature with embedded Horizon public key
4. Verify asset SHA-256 matches signed list
5. Verify download size and hash match

### Public Key
```
MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=
```
(Ed25519, from `horizon-rust/horizon` crate `horizon-release-sign`)

## 🚫 Out of Scope

The following are NOT considered security vulnerabilities:
- Issues requiring physical access
- Issues requiring user to run malicious code
- Denial of service via network flooding
- Social engineering / phishing
- Issues in third-party software (Minecraft, Java, OS)
- Missing features / feature requests

## 📋 Security Checklist for Contributors

When submitting PRs, ensure:
- [ ] No new `unsafe` blocks without justification
- [ ] No `unwrap()`/`expect()` on external input
- [ ] All paths validated before filesystem operations
- [ ] Network calls have timeouts
- [ ] Errors don't leak sensitive information
- [ ] Dependencies reviewed for security
- [ ] `cargo audit` passes

## 📞 Contact

- **Security Email**: security@yourdomain.com
- **GitHub Security Advisories**: [Private vulnerability reporting](https://github.com/ninokiru/Bytw-mine/security/advisories/new)

---

**We take security seriously. Thank you for helping keep Horizon Offline secure!** 🔐