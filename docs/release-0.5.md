# 0.5.0 release notes

Laravel Rust 0.3 remains the framework target. Version 0.4 moved database calls to
`Connection`, `Transaction`, `Query` and `laravel::db::AssertSqlSafe`. Version 0.5
builds business management and WhatsApp Flows on that interface. The package name,
provider and existing default features stay the same.

## Choose a deployment

| Workload | Features | Access |
| --- | --- | --- |
| Send messages, including products and Flows | No default features required | Phone and messaging token |
| Receive orders and Flow completions | webhooks | Signing secret and subscription verification token |
| Manage resources | management | Restricted token and the WABA or phone required by the operation |
| Serve dynamic screens | flow-endpoint | Trusted route, app secret, private key and shared nonce claims |
| Register the public key | management and flow-endpoint | Phone and messaging permission |
| Recover asynchronous events | durable-inbox | Existing application database and Laravel queue |

Review the [operation matrix](management.md), [business fields](resources.md) and
[Flow deployment guide](flow-endpoint.md). Meta documents commerce settings in its Cloud API guide. Verify asset permissions
with a provisioned account before relying on them.
No live Meta credentials are needed for package tests.

## Upgrade checklist

1. Keep existing migrations and connection names. Install the new version and opt into
   only the required features. Keep the same application namespace for durable records.
2. Check WABA mappings before enabling new subscriptions. When one or more WABAs are
   configured the dispatcher rejects other accounts. Without mappings the app secret
   authenticates the app only. Enforce tenant authorization in listeners.
3. Review [event changes](business-events.md). Existing listeners for unknown payloads
   can stop seeing items that now have typed events. No schema changes are required.
   A newly recognized management change with entry time can have a different key
   from a pre-upgrade fallback record. Keep side effects idempotent across deployment.
4. Drain old queue workers before switching traffic. Test a signed delivery, duplicate,
   recovery and pruning with your retention and encryption settings. The synchronous
   Flow route never writes to the webhook inbox.
5. Run `whatsapp:doctor`, inspect selected resources explicitly and exercise draft
   Flows on a test device. Publication, retirement, deletion and key replacement
   are separate administrative decisions. Do not replay uncertain writes.

## Risk review

- **Destinations and credentials.** Connection configuration is trusted. Graph
  requests stay on the configured origin. A session may supply only its upload ID and
  signature. Pagination retains the original query and connection. Redirects are
  disabled. Preview, asset and profile URLs remain untrusted data.
- **Account isolation.** The client checks in-memory resource ownership where known.
  Deserializing a raw ID loses that context. A token with broad privileges still
  requires application-level authorization. Do not grant such tokens to tenants.
- **Untrusted content.** Validate submitted Flow data, bind opaque tokens to the
  expected user and reject stale or duplicate operations. Reprice orders against
  trusted inventory. Keep plaintext and raw event fields out of logs and traces.
- **Bounded work.** Collection helpers enforce page and item limits. Management
  response bodies and Flow exchange bodies have byte limits. Upload helpers accept
  bounded in-memory data. Application-defined serializers must also bound their input.
- **Cryptography.** The optional endpoint uses AWS-LC for RSA, RustCrypto AES-GCM
  for Meta's 16-byte IV, and zeroize for key input and plaintext buffers. The
  AWS-LC native build adds platform tooling. It uses a separate version of
  `untrusted` from ring. The management feature alone does not add AWS-LC.
  The application owns nonce retention and key rotation.
- **Persistence.** Existing payload encryption, terminal retention and pruning apply
  to new events. The package adds no customer, inventory or submission tables.

Run the [validation commands](../AGENTS.md) and the isolated PostgreSQL tests in
[CI](https://github.com/5antiago/whatsapp-for-laravel-rust/blob/main/.github/workflows/ci.yml). Run the [offline example](../examples/business/main.rs)
and inspect the local crate before publishing. Packaging does not grant authorization
to publish or change tags.
