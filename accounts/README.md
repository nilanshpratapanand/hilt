# Hilt accounts server

Set up (from this folder):

1. `npx wrangler d1 create hilt-accounts`, put the id in `wrangler.toml`.
2. `npx wrangler d1 execute hilt-accounts --remote --file=schema.sql`
3. `node keygen.mjs`
4. Google Cloud console: create a Web OAuth client with redirect URI `<BASE_URL>/auth/callback`.
5. `npx wrangler secret put NAME` for SIGNING_KEY, GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET, RAZORPAY_KEY_ID, RAZORPAY_KEY_SECRET, RAZORPAY_WEBHOOK_SECRET.
6. Set BASE_URL, then `npx wrangler deploy`.
7. Razorpay (test mode): webhook `<BASE_URL>/webhook`, events `order.paid` and `refund.processed`. Turn on automatic capture.

Build the app with both set:

    $env:HILT_ACCOUNTS_URL="<BASE_URL>"; $env:HILT_LICENSE_PUBKEY="<hex>"; npm run tauri build

Test: `npm test`
