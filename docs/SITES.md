# Monitter Sites

Sites publishes a reviewed, read-only snapshot from a local task through the existing Monitter Cloudflare Worker. A visitor opens an ordinary HTTPS link such as `https://share.example.com/demo/` on a phone or desktop. The visitor needs no app, account or Headscale membership.

The persistent GPUI server makes an outbound WebSocket connection over HTTPS port 443. No inbound firewall rule, router forwarding, separate tunnel or Headscale change is required. **The server must stay online.** If the machine sleeps, loses connectivity or shuts down, the link becomes unavailable. On restart, the server reconnects unexpired publications unless paused.

## Publish from the desktop

1. Open **Commands → Sites**. Select a local task. The task picker prioritizes the active task and shows up to 40 recent local tasks.
2. Enter a title and a path relative to the task directory, for example `report.md`, `demo.html` or `dist`. Use a dedicated output folder with an `index.html` for multiple files. Use relative asset URLs such as `./assets/app.js` so they stay under the slug.
3. Choose **Stage draft**, inspect all the files and use **Preview draft**. The private preview URL works on this computer for up to 15 minutes. Staging copies the files. Changing the originals never updates the published version automatically.
4. Choose a slug such as `demo` or leave it blank for a random 32-character address. An existing site keeps its slug when blank. Slugs have 3–63 lowercase letters, digits or hyphens, beginning with a letter or digit. Leave the hostname blank for the primary relay address or enter an approved hostname such as `share.example.com`.
5. Choose an expiry and optionally a password of 8–128 bytes. A blank password preserves any existing password. Visitors enter any username and the site password in the browser login dialog. Use a unique password. Anyone with an unprotected URL can read all the files, including unlinked assets.
6. Choose **Review and publish**, then **Confirm publish**. **Published** means the relay has acknowledged the publisher. Use **Refresh status** to check reconnection, then **Copy link**. Confirm that DNS and TLS work from another network before sending a custom link.

To update, select the publication, restage, review and republish. Rollback swaps the two most recent live revisions and keeps the address, password and expiry. **Pause all sites** survives restart. **Unpublish** takes a link offline and keeps the latest draft. Remove the draft to delete the local copy. Previously downloaded files cannot be recalled. The relay retains the slug's owner hash to prevent someone else from taking over old links.

A new publish replaces the desired configuration immediately. An incorrect credential, unavailable hostname or occupied slug can take the previous version offline until corrected. Record the previous settings before a change. If a relay credential becomes invalid, refresh Sites to stop the local connections. Pause and unpublish remain available.

### Preparing drafts with an agent

Ask a local agent with collaboration enabled to prepare a site in its task folder. It can call `site_create` with `{"path":"dist","title":"Results"}`, use the returned site ID in `site_update`, and request a local `site_preview` with the site ID and revision. Open Sites and refresh to review. Only the desktop owner can publish via the Sites interface. A stale revision cannot be published after the agent replaces it.

### Content limits

- Up to 32 sites per profile, 256 entries per snapshot, 4 MiB per file and 24 MiB total. Paths use ASCII letters, numbers, underscores, hyphens, periods or spaces. Hidden files, source maps and common sensitive names are skipped during folder collection. Symlinks, hard links, special files, unsupported types and some common credential patterns are rejected. Always check the contents yourself.
- Standalone Markdown supports headings and paragraphs with escaped HTML. Single images and other supported files get a small landing page. HTML, CSS and classic scripts can be used for interactive static pages. Supported assets are listed in `src-tauri/src/sites/snapshot.rs`.
- Published pages and local previews use a sandboxed origin. Network calls from scripts, form submission, frames, workers and external scripts are blocked. Use self-contained pages or relative classic scripts. Features that require normal origin access, including browser storage and some module imports, may fail. There is no backend execution.

## Provision the existing relay

These are operator steps for a separately authorized deployment. Local drafts and preview work before deployment. No live hostname is guaranteed by checking out this branch.

1. Review `relay-cloudflare/wrangler.jsonc`. Keep the existing relay and pairing bindings, migrations and public assets. Migration `v3` adds the SQLite-backed `SiteRoom`. The Worker runs first to prevent static assets from shadowing site paths. The proposed primary Worker Custom Domain is `s.monitter.com`. Confirm the zone and check for conflicting DNS records before deploying. For another primary, change the route, set `SITES_HOST` to that lowercase hostname and set the desktop relay origin below. Existing controller hosts default to `api.monitter.com` and `monitter-opaque-relay.soyrex.workers.dev`. Use `RELAY_HOSTS` to specify the complete comma-separated list if different.
2. Generate a high-entropy signing secret, for example 32 random bytes encoded as hex. Store it as the Worker's `SITES_PUBLISH_TOKEN` secret and in the operator's secret manager. Use secure secret input, never a tracked file or a shared command line. Deploy the reviewed Worker and ensure the primary domain has active HTTPS and permits WebSocket upgrades.
3. On each publisher's desktop open **Sites → Custom domains → Copy verification ID**. This public ID is SHA-256 of the installation's randomly generated secret key. Keep the profile's private `sites/library.json` secure. Loss of that key loses the ability to reclaim existing primary slugs.
4. In `relay-cloudflare`, provide the signing secret through a secure environment as `SITES_PUBLISH_TOKEN`. Run the following for the verified user. The helper creates a new file with mode 0600 and refuses to overwrite an existing one.

```sh
node sites-admin.mjs issue "$PUBLISHER_ID" /private/new/relay.json
```

5. Securely deliver that file to the publisher. Install it as `sites/relay.json` in the GPUI profile with mode 0600 and keep `sites/` at 0700. Use the absolute `MONITTER_GPUI_PROFILE_DIR` if configured. Otherwise the profile is `com.monitter.gpui.experimental` under `$XDG_DATA_HOME` (default `~/.local/share`) on Linux or `~/Library/Application Support` on macOS. Select **Refresh status**. The file contains `{"token":"<scoped signature>"}`. Optional `"relay":"https://s.monitter.com"` changes the primary origin. Development permits HTTP only on `127.0.0.1`.

The signature binds the token to one publisher. Never give the signing secret to desktop users. Rotation invalidates existing credentials on their next handshake and requires reissuing them. Disconnect ongoing sessions separately if immediate revocation is required.

## Assign a subdomain

A user controls the public hostname. The operator verifies ownership, authorizes the publisher and provisions HTTPS. A DNS alias alone cannot complete this process.

1. The user publishes one TXT record at `_monitter.share.example.com` containing the full verification ID copied from Sites. In a DNS editor for `example.com`, the relative record name is `_monitter.share`.
2. The operator checks the requested ID against the issued publisher and runs `node sites-admin.mjs verify share.example.com "$PUBLISHER_ID"` from `relay-cloudflare`. This reads DNS and outputs a mapping only if the single TXT record matches. Merge the result with existing entries in the Worker's **string** variable `SITES_CUSTOM_HOSTS`. For example, the variable value is `{"share.example.com":"<64 lowercase hex characters>"}`. Preserve the other entries on subsequent deployments. Never assign controller hosts or the primary hostname.
3. Configure one of the following routes and wait for active DNS, hostname validation and a valid certificate.
   - **Same Cloudflare account with an active zone.** Add `{"pattern":"share.example.com","custom_domain":true}` to the Worker routes. [Worker Custom Domains](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/) handle DNS and certificates. Leave the hostname free of conflicting CNAME records.
   - **User-managed external zone.** Configure [Cloudflare for SaaS](https://developers.cloudflare.com/cloudflare-for-platforms/cloudflare-for-saas/start/getting-started/) with [the Worker as origin](https://developers.cloudflare.com/cloudflare-for-platforms/cloudflare-for-saas/start/advanced-settings/worker-as-origin/). Use a dedicated provider zone or carefully scoped routing to avoid intercepting unrelated traffic. Register the exact custom hostname. Supply the user with the provider's CNAME target and any required validation records. The user points `share.example.com` to that target. Use `s.monitter.com` only if configured as that target. Review account eligibility and costs before enabling this option.
4. The user enters `share.example.com` and a slug in Sites. The publisher always authenticates against the primary relay. An unregistered hostname is refused. Recheck proof when changing owners. To retire a domain, remove the mapping and routing, remove the DNS records and close the associated publications. The TXT verification is an operator check, with no background monitoring.

## Relay behavior and verification

Sites uses a separate host and Durable Object class alongside the existing encrypted controller relay. A publisher opens `/_sites/<slug>` with a scoped bearer token, private key, optional target hostname, expiry and optional salted password verifier. Each object is keyed by host, assigned owner (for custom hosts) and slug. It stores the key hash and holds the current connection in memory. A replacement from the same owner supersedes the older socket.

Visitors can use GET or HEAD. The Worker sends only a request ID and a normalized relative path to the publisher. The publisher checks the selected manifest and SHA-256 before returning bytes. Unknown paths fail. The relay uses no-store responses, request limits, timeouts, an expiry check and a 45-second heartbeat lease. Site contents and visitor Basic credentials are visible to the relay over TLS. Public traffic is separate from the encrypted phone protocol. The relay keeps no persistent copy of site content. Active Sites use [standard Durable Object WebSockets](https://developers.cloudflare.com/durable-objects/best-practices/websockets/) and can incur duration costs. Review logging, rate limits and billing before public rollout.

For local verification use the project's managed build queue. Install the root and relay npm lockfiles and Chromium for Playwright. From `relay-cloudflare` run `npm run check`, `npm run test:sites` and `npm test` with `MONITTER_TEST_RELAY_URL` and `MONITTER_TEST_RESOLVE_IP` unset. From the repository root run the following using the GPUI toolchain.

```sh
cargo test --locked --manifest-path desktop-gpui/Cargo.toml -p monitter --lib -- sites:: sites_draft collaboration_mcp::tests
node relay-cloudflare/test/desktop-sites.mjs "$MONITTER_LIB_TEST_EXECUTABLE"
npm run build:gpui
```

Set `MONITTER_LIB_TEST_EXECUTABLE` to the absolute path of the Rust lib test executable printed by Cargo. The Node test runs the ignored publisher fixture with an isolated temporary profile, a local Worker and Chromium. It simulates the custom host inside workerd. It never sets public DNS or uses a live relay.
