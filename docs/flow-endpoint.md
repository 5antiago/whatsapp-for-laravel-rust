# Encrypted Flow data exchange

Enable `flow-endpoint` for a synchronous Laravel route. Add `management` on
the administrative deployment that registers the phone's key. Sending a static
Flow or processing its completion does not require an RSA key.

## Prepare a deployment

1. Generate a dedicated 2048-bit RSA pair for each messaging account in your
   secret management environment. Follow [Meta's key instructions](https://developers.facebook.com/documentation/business-messaging/whatsapp/flows/guides/whatsapp-business-encryption).
   Keep the private key encrypted at rest. Deliver PKCS#8 DER bytes from your
   secrets provider at runtime. For a mounted secret, restrict file access to
   the application identity and keep it outside the web root and repository.
2. Construct `FlowEndpoint::new(app_secret, private_der)?` per trusted route.
   The constructor validates the key and derives the public PEM locally.
   It wipes the input DER buffer on return. Do not log key material, Graph
   responses, original bodies, decrypted data, tokens or customer identifiers.
   Turn off body capture in middleware and proxies for this route.
3. Adapt [the Laravel provider and handler](../examples/business/exchange.rs).
   The example uses `FEEDBACK_APP_SECRET` and `FEEDBACK_KEY_PATH`. Register
   `FeedbackProvider` with the application's providers. Resolve the endpoint
   through `Inject<FlowEndpoint>`. Multiple accounts need distinct route bindings
   or provider types. Never select a key using an unverified request field.
4. Replace the demonstration claim set with an atomic shared insert-if-absent.
   The callback receives a SHA-256 digest of the AES key and IV. Return true
   only for the first claim, false for duplicates and `Err(HandlerError)` on
   storage failure. Keep claims across restarts and replicas while that key can
   decrypt requests. A duplicate cannot safely receive a different response under
   the same AES key and response IV. Do not release a claim after a timeout.
   The demo set stops after 1,000 entries and loses state on restart.
5. Serve the POST route over HTTPS. Configure the draft's endpoint URI, then
   call `client.register_flow_key(&endpoint).await?` once per phone. This
   explicitly **replaces** the advertised public key. Only the derived public
   PEM is uploaded. Use `client.flow_key().await?` to compare the returned
   key and verify that `business_public_key_signature_status` is `VALID`.
   Both calls require the selected phone and a system user token with
   `whatsapp_business_messaging`. Do not register keys during boot or health checks.
6. Test the encrypted ping, draft navigation, authorization and failure paths.
   For rotation prepare the replacement first. Coordinate the route cutover and
   explicit public key replacement for every affected phone. Verify signatures,
   key status and ping before retiring the old route and claims. Old clients
   can receive 421 and fetch a new public key. The package never probes other keys.

## Request contract

The route caps the original body at 1 MiB. Use `endpoint.limit(bytes)?` to lower
it. It checks HMAC-SHA256 over the original bytes before decoding JSON or Base64.
AWS-LC unwraps the AES key with RSA-OAEP SHA-256 and MGF1 SHA-256. AES-128-GCM
authenticates the ciphertext with a 16-byte IV and trailing 16-byte tag. The
response uses the bitwise complement of the IV, appends the tag and returns
standard Base64 text. Plaintext replies over 1 MiB fail. The local timeout
is eight seconds. Budget any database and external calls within it.

The endpoint answers data API 3.0 pings and acknowledges client error notifications
after claiming the request. The handler handles INIT, BACK and data_exchange.
Validate the token against server-side tenant and sender state and check the
screen and data before permitting any side effect. The bundled handler returns
only public screen data. The offline feedback document is static. A dynamic
document must declare its data API version, routing model and screen data.
Use `FlowResponse::screen(name, serializable_object)` to choose a response.
Do not enqueue these requests as webhook events.

| HTTP result | Meaning |
| --- | --- |
| 200 | Encrypted reply |
| 400 | Malformed envelope, unsupported action or protocol version |
| 409 | Duplicate nonce claim |
| 413 | Body cannot be read within the limit |
| 421 | Key, encoding, IV or authentication failure |
| 432 | Missing or incorrect signature |
| 500 or 504 | Application, claim or encryption failure, or local deadline |

The package records duration and error counts without content. The digest guard
is separate from durable webhook deduplication. Make application operations
idempotent even if a customer repeats them in a fresh encrypted request.

## Interoperability

Run `cargo test --locked --all-features --test flow_endpoint`.
The [Node.js fixture generator](../tests/fixtures/flow-vector.cjs) uses Node crypto
independently of Rust. It mirrors [Meta's encryption example](https://github.com/WhatsApp/WhatsApp-Flows-Tools/blob/main/examples/endpoint/nodejs/basic/src/encryption.js)
from the client side. It emits test-only key material and expected response bytes.
Never deploy the fixture. Run `node tests/fixtures/flow-vector.cjs` only to replace
the test vectors. See [Meta's endpoint guide](https://developers.facebook.com/documentation/business-messaging/whatsapp/flows/guides/implementingyourflowendpoint).
