## Summary

<!-- What changed and why? Link related issues with "Fixes #123". -->

## Type of change

- [ ] Bug fix
- [ ] New feature
- [ ] Catalog / provider update
- [ ] UI / accessibility / i18n
- [ ] Documentation / tooling / packaging

## Verification

<!-- Describe how you tested the change. Include commands or screenshots for UI changes. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cd apps/desktop && npm run build`
- [ ] Checked Persian (RTL) and English (LTR), dark and light themes (if UI changed)

## Checklist

- [ ] No secrets, real credentials, personal data, or private scan databases are included.
- [ ] Changes respect the public-data-only, local-first, no-bypass rules in CONTRIBUTING.md.
- [ ] Attribution/licensing was preserved for catalog and third-party asset changes.
