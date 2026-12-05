# Working on WhatsApp for Laravel Rust

- Keep code, documentation, tests, and commit messages in English.
- Depend on Laravel Rust's public facade. Read the guides shipped with the locked
  framework version and inspect its source for integration details.
- Keep message and identifier validation independent of Laravel. The provider
  composes the typed config, connection, and routes. Keep Meta wire formats in
  their messaging and webhook modules.
- Keep credentials and customer data out of error formatting and default logs.
  Redact configured credentials from structured API error data. Callers can access
  remote error details explicitly, so treat those fields as sensitive.
- Authenticate exact webhook bytes before decoding. Keep the streaming body cap.
- Keep message sends free of transport retries and redirects. Preserve uncertain
  outcomes and make webhook replay semantics explicit.
- Use Laravel's native event dispatcher and app-scoped HTTP fakes. Use local
  loopback for real transport behavior. Tests require no Meta credentials.
- Read [the architecture](docs/architecture.md) before changing integration seams.
- Build and inspect the crate locally. Get explicit authorization before any publish or push.

## Validation

Run the same matrix as the CI workflow.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo check --locked --all-targets --all-features
cargo test --locked --all-features
cargo test --locked
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features testing
cargo doc --locked --no-deps --all-features
cargo package --locked
```
