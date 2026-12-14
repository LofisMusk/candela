# Self-hosting

Candela runs as one server binary plus PostgreSQL. Optional: an ntfy server for push and an SMTP account for emails.

> The server is in early development. This guide describes the target setup; options marked *(planned)* aren't implemented yet.

## Requirements

- A Linux host (x86_64 or arm64) with 1 GB RAM or more.
- A domain name with HTTPS (needed for passkeys and secure cookies), e.g. `candela.example.com`.
- SMTP credentials for verification and password-reset emails.

## Option A: Docker Compose (recommended)

```bash
git clone https://github.com/LofisMusk/candela.git
cd candela/deploy
cp .env.example .env
```

Edit `.env`:
- `CANDELA_PUBLIC_URL`: the public HTTPS URL.
- `POSTGRES_PASSWORD`: a long random value.
- `CANDELA_SECRET_KEY` (required): 32 random bytes as base64 (`openssl rand -base64 32`). It encrypts stored provider keys; **back it up**, because losing or changing it means users must re-enter their keys (the server then ignores the old ones and logs a warning).
- `CANDELA_JWT_SECRET`: another random value, at least 32 characters (`openssl rand -base64 48`).
- `CANDELA_REGISTRATION`: `open` (default; anyone can sign up and must verify their email) or `closed`.
- `CANDELA_NATIVE_REDIRECT_URIS` (default `candela://auth`): comma-separated redirect URIs the native apps' passkey sign-in may return to, compared exactly. Leave it alone unless you build an app with another callback (e.g. a loopback `http://127.0.0.1:<port>/…` for a desktop app).
- `CANDELA_TRUST_PROXY`: `true` when the server is only reachable through your reverse proxy (the compose file binds it to `127.0.0.1`), so rate limiting sees real client IPs from `X-Forwarded-For`. Leave it `false` if clients can reach port 8080 directly.
- `CANDELA_ATTACHMENT_MAX_SIZE` (default `10MiB`) and `CANDELA_ATTACHMENT_QUOTA` (default `1GiB` per user): limits for journal screenshots. Sizes are bytes or a number with `KiB`/`MiB`/`GiB` (or decimal `KB`/`MB`/`GB`).
- SMTP settings: `SMTP_HOST`, `SMTP_TLS` (`starttls`, `tls` or `none`), `SMTP_PORT` (defaults to 587, or 465 with `tls`), `SMTP_USER` + `SMTP_PASSWORD` (both or neither), `SMTP_FROM`. Without `SMTP_HOST` the server writes every email, including verification and reset links, to its log at info level: handy for a first test, but anyone who can read the log can take over accounts.

The server checks all variables at startup and lists every missing or invalid one before exiting.

Journal attachments (screenshots) are stored as files on the `data` volume: the compose file sets `CANDELA_DATA_DIR=/var/lib/candela/data` and the server keeps them in `attachments/` below it. The server creates the directory at startup and refuses to start if it is not writable. Back the volume up with the database (see [Backups](#backups)).

```bash
docker compose up -d
docker compose logs -f server
```

Put a reverse proxy with TLS in front (Caddy example):

```
candela.example.com {
    reverse_proxy localhost:8080
}
```

To enable the bundled ntfy server, start with the profile: `docker compose --profile ntfy up -d` and proxy `ntfy.example.com` to port 8081.

Updating:

```bash
docker compose pull && docker compose up -d
```

Database migrations run automatically on start.

## Option B: bare metal (systemd)

1. Install PostgreSQL 16+ and create a database and user:
   ```bash
   sudo -u postgres createuser -P candela
   sudo -u postgres createdb -O candela candela
   ```
2. Get the server binary: download `candela-server-<target>` from GitHub Releases, or build it:
   ```bash
   cargo build --release -p candela-server
   sudo install -m 755 target/release/candela-server /usr/local/bin/
   ```
3. Create `/etc/candela/candela.env` with the same variables as `deploy/.env.example` (set `DATABASE_URL=postgres://candela:...@localhost/candela` and `CANDELA_DATA_DIR=/var/lib/candela/data`, which the unit below makes writable). Run `chmod 600` on it.
4. Create a system user and unit `/etc/systemd/system/candela.service`:
   ```ini
   [Unit]
   Description=Candela server
   After=network-online.target postgresql.service
   Wants=network-online.target

   [Service]
   User=candela
   EnvironmentFile=/etc/candela/candela.env
   ExecStart=/usr/local/bin/candela-server
   WorkingDirectory=/var/lib/candela
   Restart=on-failure
   NoNewPrivileges=true
   ProtectSystem=strict
   ProtectHome=true
   StateDirectory=candela

   [Install]
   WantedBy=multi-user.target
   ```
   ```bash
   sudo useradd --system --home /var/lib/candela candela
   sudo systemctl daemon-reload && sudo systemctl enable --now candela
   ```
5. Add a reverse proxy with TLS (Caddy/nginx) as in option A, and set `CANDELA_TRUST_PROXY=true` if port 8080 is not reachable from outside.

## Web app routes used in emails

Emails link to `<CANDELA_PUBLIC_URL>/verify-email#token=…` and `<CANDELA_PUBLIC_URL>/reset-password#token=…`. The token sits in the URL fragment, so it never reaches the server or proxy access logs. Serve the web app on the same origin as the API.

## Backups

Back up three things together:

- the PostgreSQL database (`pg_dump`);
- the journal attachments: `$CANDELA_DATA_DIR/attachments` (the `data` volume with Docker Compose, `/var/lib/candela/data` with systemd), e.g. `docker run --rm -v candela_data:/data -v "$PWD":/backup alpine tar czf /backup/candela-data.tgz -C /data .`;
- the `CANDELA_SECRET_KEY`.

Take the database dump and the attachments copy at about the same time. If they drift apart after a restore, nothing breaks: files without a database row are removed by the server's hourly sweep (once they are an hour old), and an attachment whose file is missing answers `404`.

## Push notifications

Users pick their channels in Settings → Notifications; the client contract is in [api-notifications.md](api-notifications.md).

- **ntfy:** set `CANDELA_NTFY_URL` to the ntfy server the Candela server publishes to: the bundled one (`http://ntfy:80` with the compose profile), your own, or `https://ntfy.sh`. If users reach it under another address than the server does (the bundled one behind your proxy), set `CANDELA_NTFY_PUBLIC_URL` to that address (e.g. `https://ntfy.example.com`); it is the URL users add in the ntfy app. `CANDELA_NTFY_TOKEN` is an optional access token (`Authorization: Bearer`) for an ntfy server with access control. Each user gets a long random topic, shown in Settings with a "generate new topic" button. On iOS, users install the ntfy app. A self-hosted ntfy needs `upstream-base-url: https://ntfy.sh` for instant delivery to iOS (the compose file sets it). Without `CANDELA_NTFY_URL` the ntfy channel is unavailable.
- **Web Push (installed PWA) and UnifiedPush (Android):** these need a VAPID key pair. By default the server generates one on first use and stores it in the database (`push_vapid_keys`), encrypted with `CANDELA_SECRET_KEY`. To manage it yourself, set `CANDELA_VAPID_PRIVATE_KEY` (the raw P-256 private key, base64url, e.g. from `npx web-push generate-vapid-keys`); `CANDELA_VAPID_PUBLIC_KEY` is optional and only checked against it. `CANDELA_VAPID_SUBJECT` is the contact push services may use (`mailto:you@example.com` or an `https:` URL; default `CANDELA_PUBLIC_URL`). **Changing the key pair** (or `CANDELA_SECRET_KEY` while the server holds a stored pair) breaks every existing subscription: the apps subscribe again when they notice. If the stored pair cannot be decrypted, Web Push stops and the log says so; restore the old `CANDELA_SECRET_KEY`, or delete the row (`DELETE FROM push_vapid_keys;`) to start over with a new pair.
- **UnifiedPush distributors:** users install a distributor (e.g. the ntfy app, pointed at your ntfy server or ntfy.sh) and pick it in the Candela app; no extra server setup is needed.
- **Endpoint safety:** the server only sends to `https` endpoints on public addresses and never follows redirects, so a user cannot make it call into your network. The hosts in `CANDELA_NTFY_URL`/`CANDELA_NTFY_PUBLIC_URL` are exempt (a self-hosted ntfy as UnifiedPush distributor). For a LAN-only setup with other private distributors, `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS=true` turns the check off; only do that if you trust every user.
- **Email** is an opt-in channel per user (off by default, never a fallback) and uses the SMTP settings above.

## Using the hosted web app on GitHub Pages

Without a domain of your own, you don't need to host the web app: the build at **https://lofismusk.github.io/candela/** (or the custom domain the project uses, see below) works with any Candela server, and each user enters their server's address on the sign-in screen.

1. Give the server a public HTTPS address, e.g. a free DuckDNS subdomain: see [Free subdomain (DuckDNS + Let's Encrypt)](#free-subdomain-duckdns--lets-encrypt).
2. Allow the Pages site on the server (CORS for `https://lofismusk.github.io`, links to `https://lofismusk.github.io/candela/`, passkeys for `lofismusk.github.io`): see [Web app on GitHub Pages](#web-app-on-github-pages).
3. Open https://lofismusk.github.io/candela/, enter the server's address (`candela-demo.duckdns.org` is enough; `https://` is added) under **Server** and press **Connect**. The app checks `https://<server>/healthz` first and says what is wrong: not reachable or not allowing this site, not a Candela server, or no answer. The choice is remembered on this device (Settings → Account shows it). Changing it signs you out. Data kept on the device per server, such as unsynced drawings, stays with the server it belongs to.
4. On a phone, add the page to the home screen (iOS: Share → Add to Home Screen) to install it as an app; Web Push works from the installed app.

How it is published: `.github/workflows/pages.yml` builds the web app with the chart engine on every push to `main` that touches `apps/web/`, `crates/` or the workflow (or by hand: Actions → "Web on GitHub Pages" → Run workflow), and deploys it. Settings → Pages → Source must be "GitHub Actions". To pre-fill the Server field, set the repository variable `CANDELA_DEFAULT_SERVER_URL` (Settings → Secrets and variables → Actions → Variables, e.g. `https://candela-demo.duckdns.org`) and run the workflow again; users can still change it. Without the variable, new visitors are asked for an address. Plain `http://` addresses only work for `localhost`: browsers block an https page from calling http servers.

**Custom domain.** To serve the web app from your own domain at the apex (`https://example.com/` instead of a subpath):

1. Set the repository variable `PAGES_BASE_PATH=/` (Settings → Secrets and variables → Actions → Variables; empty means `/<repo>/`) and run the workflow again, so the app, its service worker and manifest live at `/`.
2. Settings → Pages → Custom domain: enter `example.com`, save, and tick "Enforce HTTPS" once the certificate is issued.
3. At your DNS provider, point the apex at GitHub Pages: `A` records `185.199.108.153`, `185.199.109.153`, `185.199.110.153`, `185.199.111.153` and `AAAA` records `2606:50c0:8000::153`, `2606:50c0:8001::153`, `2606:50c0:8002::153`, `2606:50c0:8003::153` (optionally a `www` `CNAME` to `<user>.github.io`).
4. Verify the domain for your GitHub account (profile Settings → Pages → Add a domain, then the `TXT` record it shows), so nobody else can claim it for their Pages site.
5. On the server, use the new origin in the settings from [Web app on GitHub Pages](#web-app-on-github-pages): `CANDELA_CORS_ORIGINS=https://example.com`, `CANDELA_WEB_URL=https://example.com`, `CANDELA_WEBAUTHN_RP_ID=example.com`, `CANDELA_WEBAUTHN_ORIGINS=https://example.com`. The RP ID changes, so passkeys created on `<user>.github.io` stop working; switch before users create passkeys. Installed apps and stored server choices belong to the old address too, so users add the app to the home screen again.

A fork deploys to `https://<user>.github.io/<repo>/` the same way (the build takes the repository name as its path); use that origin in the server settings above.

If you serve the web app yourself on the server's origin instead (e.g. `apps/web/dist` behind the same reverse proxy, API under `/api`), none of this is needed: a default build talks to its own origin, and the Server field shows that address.
