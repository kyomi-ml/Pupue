## Summary

<!-- What changes and why? -->

## Validation

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test --all-targets`
- [ ] Release build + `--selftest --deep` (if release/security path changed)
- [ ] Real hardware flash smoke (if firmware/flash changed); otherwise state "not flashed"
- [ ] Docs/CHANGELOG updated when user-visible

## Risk and notes

<!-- Known limitations, migration, or follow-ups -->
