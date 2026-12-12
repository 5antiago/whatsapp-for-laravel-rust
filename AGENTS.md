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
- Keep each connection's credentials on that client's requests. Resolve webhook
  replies by receiving phone number and check a configured business account ID.
- Scope media retrieval and deletion by phone number. Authenticate only approved
  media destinations. Bound streamed downloads and publish verified files without
  overwriting the destination.
- Use Laravel's native event dispatcher and app-scoped HTTP fakes. Use local
  loopback for real transport behavior. Tests require no Meta credentials.
- Read [the architecture](docs/architecture.md) before changing integration seams.
- Keep the inbox transaction separate from queue delivery and listener execution.
  Scope persistence by application and verify configured phone ownership when processing jobs.
- Verify PostgreSQL and SQLite separately before claiming compatibility. Use a disposable
  database for the ignored PostgreSQL test. See [the reliability guide](docs/reliability.md).
- Build and inspect the crate locally. Get explicit authorization before any publish or push.

- Keep Graph cursors bound to their connection and query. Never follow pagination or preview links.
- Keep the synchronous Flow endpoint separate from webhook jobs. Verify signed bytes and claim each key/IV digest before replying.
- Preserve decimal order prices and treat Flow submissions as untrusted input.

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
cargo test --locked --no-default-features --features media
cargo test --locked --no-default-features --features media,testing
cargo test --locked --no-default-features --features webhooks
cargo test --locked --no-default-features --features webhooks,testing
cargo test --locked --no-default-features --features queue
cargo test --locked --no-default-features --features queue,webhooks
cargo test --locked --no-default-features --features durable-inbox
cargo test --locked --no-default-features --features delivery-tracking
cargo test --locked --no-default-features --features notifications
cargo test --locked --no-default-features --features management
cargo test --locked --no-default-features --features management,testing
cargo test --locked --no-default-features --features flow-endpoint
cargo test --locked --no-default-features --features management,flow-endpoint
cargo doc --locked --no-deps --all-features
cargo package --locked
```

## Agent skills

### Issue tracker

Issues and specs live in this repo's GitHub Issues (via the `gh` CLI). See `docs/agents/issue-tracker.md`.

### Triage labels

Default vocabulary: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
