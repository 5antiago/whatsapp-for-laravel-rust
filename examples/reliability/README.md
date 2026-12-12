# Production reliability example

Run this example from the package root. Use a separate working database so the example's queue tables and application receipt table stay isolated.

```sh
export APP_ENV=local
export CACHE_STORE=memory
export DB_CONNECTION=sqlite
export DATABASE_URL=sqlite://whatsapp-example.sqlite?mode=rwc
export QUEUE_CONNECTION=database
export WHATSAPP_WEBHOOK_ENABLED=true
export WHATSAPP_APP_SECRET=example-local-secret
export WHATSAPP_VERIFY_TOKEN=example-local-token
export WHATSAPP_WEBHOOK_PROCESSING=durable
export WHATSAPP_APPLICATION_SCOPE=reliability-example
export WHATSAPP_DELIVERY_TRACKING_ENABLED=true

cargo run --example reliability --all-features -- migrate
cargo run --example reliability --all-features -- whatsapp:doctor --probe-queue
cargo run --example reliability --all-features -- serve
```

In two other terminals with the same environment, run the worker and scheduler.

```sh
cargo run --example reliability --all-features -- queue:work database --queue=whatsapp
cargo run --example reliability --all-features -- schedule:work
```

You can post a signed test fixture without contacting Meta. Run the following command from the package root. Invoke it twice to send the same event again.

```sh
python - <<'PY'
import hashlib
import hmac
import os
import urllib.request

body = open("tests/fixtures/webhook.json", "rb").read()
signature = hmac.new(os.environ["WHATSAPP_APP_SECRET"].encode(), body, hashlib.sha256).hexdigest()
request = urllib.request.Request(
    "http://127.0.0.1:8000/webhooks/whatsapp",
    body,
    {"Content-Type": "application/json", "X-Hub-Signature-256": f"sha256={signature}"},
)
print(urllib.request.urlopen(request).status)
PY
cargo run --example reliability --all-features -- whatsapp:inbox:stats
```

Inspect the processed count with `whatsapp:inbox:stats`. The listener inserts one receipt per message identity using a unique key. Put your own database changes in the same transaction as that receipt. For a recovery exercise, stop the worker, post a different signed event, and verify that it remains pending. Start the worker again. If a job was never submitted, `whatsapp:inbox:recover` submits it. The [native worker and recovery tests](../../tests/reliability.rs) simulate a queue write failure and a worker that loses its lease after starting its listener.

Set `WHATSAPP_ACCESS_TOKEN`, `WHATSAPP_PHONE_NUMBER_ID`, `WHATSAPP_BUSINESS_ACCOUNT_ID`, and `WHATSAPP_API_VERSION` for the named `support` connection. To enable the second connection, set `EXAMPLE_ORDERS_TOKEN`, `EXAMPLE_ORDERS_PHONE_ID`, and `EXAMPLE_ORDERS_ACCOUNT_ID`. Configure a Laravel `APP_KEY`. After Meta approves the `order_ready` template for this account and the test recipient has consented, you can queue a real notification.

```sh
cargo run --example reliability --all-features -- example:notify "$TEST_RECIPIENT"
cargo run --example reliability --all-features -- whatsapp:delivery:inspect "$PROVIDER_MESSAGE_ID" --connection orders
```

The queue command returns a Laravel job ID. The delivery inspector takes the provider's message ID from a Meta status notification. Use the [operational guide](../../docs/reliability.md) for deployment, retry, privacy, and retention details.
