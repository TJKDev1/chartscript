## What and why

Closes #

## Checklist

- [ ] Conventional Commit title (`type(scope): summary`)
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes
- [ ] The language docs say what the code does; a language change has an ADR
- [ ] Each new rule has a passing and a failing script test that cites its section
- [ ] Each new error has a test of its full text
- [ ] No input can panic, hang or allocate without bound
- [ ] Public items documented
