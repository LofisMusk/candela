# Self-hosting

Candela runs as one server binary plus PostgreSQL. The server also serves the web app, so one HTTPS address gives you the app (installable as a PWA), the API and the real-time WebSocket. Optional: an ntfy server for push and an SMTP account for emails.

> The server is in early development. This guide describes the target setup; options marked *(planned)* aren't implemented yet.

> **License.** Candela is under the [GNU AGPL-3.0](../LICENSE). Running the official image or an unchanged build needs nothing from you. If you run a **modified** version for other people, section 13 of the license asks you to offer them its source: publish your fork (for example on GitHub) and link it where your users see it, such as your sign-in page or announcement.

## Requirements

- A Linux host (x86_64 or arm64) with 1 GB RAM or more.
- A host name with HTTPS (needed for passkeys, Web Push and installing the PWA): your own domain, e.g. `example.com` (see [Own domain](#own-domain-web-app-and-api-on-one-origin)), or a free DuckDNS subdomain with a Let's Encrypt certificate (see [Free subdomain](#free-subdomain-duckdns--lets-encrypt)).
- SMTP credentials for verification and password-reset emails.

## Option A: Docker Compose (recommended)

```bash
git clone https://github.com/LofisMusk/candela.git
cd candela/deploy
cp .env.example .env
```

Edit `.env`:
- `CANDELA_PUBLIC_URL`: the public HTTPS URL of this server, where users open the web app too.
- `CANDELA_CORS_ORIGINS`, `CANDELA_WEB_URL`, `CANDELA_WEBAUTHN_RP_ID`, `CANDELA_WEBAUTHN_ORIGINS`: only when a web app on another origin should use this server; see [Web app on GitHub Pages](#web-app-on-github-pages).
- `CANDELA_WEB_DIR`: the web app build the server serves at `/`. The Docker image sets it to the build it bundles; set it to empty to serve only the API.
- `POSTGRES_PASSWORD`: a long random value.
- `CANDELA_SECRET_KEY` (required): 32 random bytes as base64 (`openssl rand -base64 32`). It encrypts stored provider keys; **back it up**, because losing or changing it means users must re-enter their keys (the server then ignores the old ones and logs a warning).
- `CANDELA_JWT_SECRET`: another random value, at least 32 characters (`openssl rand -base64 48`).
- `CANDELA_REGISTRATION`: `open` (default; anyone can sign up and must verify their email) or `closed`.
- `CANDELA_NATIVE_REDIRECT_URIS` (default `candela://auth`): comma-separated redirect URIs the native apps' passkey sign-in may return to, compared exactly. Leave it alone unless you build an app with another callback (e.g. a loopback `http://127.0.0.1:<port>/…` for a desktop app).
- `CANDELA_TRUST_PROXY`: `true` when the server is only reachable through your reverse proxy (the compose file binds it to `127.0.0.1`), so rate limiting sees real client IPs from `X-Forwarded-For`. Leave it `false` if clients can reach port 8080 directly.
- `CANDELA_ATTACHMENT_MAX_SIZE` (default `10MiB`) and `CANDELA_ATTACHMENT_QUOTA` (default `1GiB` per user): limits for journal screenshots. Sizes are bytes or a number with `KiB`/`MiB`/`GiB` (or decimal `KB`/`MB`/`GB`).
- `CANDELA_DATABENTO_API_KEY`, `CANDELA_DATABENTO_MONTHLY_BUDGET_USD`, `CANDELA_DATABENTO_EQUITY_DATASET`, `CANDELA_ADMINS`: optional paid history for CME futures and US stocks; see [Databento](#databento-optional-paid-history).
- `CANDELA_LOGOS` (default `true`), `CANDELA_ELBSTREAM_LOGOS` (default `true`), `CANDELA_LOGO_DEV_SECRET_KEY`, `CANDELA_LOGO_CACHE_SIZE` (default `50MiB`): logos of coins and companies; see [Logos](#logos).
- `CANDELA_CALENDAR_SOURCES` (default `true`): fetch public economic calendars; see [Event calendar](#event-calendar).
- SMTP settings: `SMTP_HOST`, `SMTP_TLS` (`starttls`, `tls` or `none`), `SMTP_PORT` (defaults to 587, or 465 with `tls`), `SMTP_USER` + `SMTP_PASSWORD` (both or neither), `SMTP_FROM`. Without `SMTP_HOST` the server writes every email, including verification and reset links, to its log at info level: handy for a first test, but anyone who can read the log can take over accounts.

The server checks all variables at startup and lists every missing or invalid one before exiting.

Journal attachments (screenshots) are stored as files on the `data` volume: the compose file sets `CANDELA_DATA_DIR=/var/lib/candela/data` and the server keeps them in `attachments/` below it. The server creates the directory at startup and refuses to start if it is not writable. Back the volume up with the database (see [Backups](#backups)).

```bash
docker compose up -d
docker compose logs -f server
```

Put a reverse proxy with TLS in front. The compose file has one: `docker compose --profile caddy up -d` starts Caddy (official image) for `CANDELA_HOST` with automatic Let's Encrypt certificates (`deploy/Caddyfile`, certificates on the `caddy_data` volume); the full walk-through is [Own domain](#own-domain-web-app-and-api-on-one-origin). Or use your own proxy, e.g. Caddy on the host; send everything to the server, not only `/api`:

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

Database migrations run automatically on start. To let the server update itself, see [Automatic updates](#automatic-updates).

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
3. Create `/etc/candela/candela.env` with the same variables as `deploy/.env.example` (set `DATABASE_URL=postgres://candela:...@localhost/candela` and `CANDELA_DATA_DIR=/var/lib/candela/data`, which the unit below makes writable). Run `chmod 600` on it. For the web app, build it (`cd apps/web && pnpm install && pnpm wasm && pnpm build`, see [apps/web/AGENTS.md](../apps/web/AGENTS.md)), copy `apps/web/dist` to e.g. `/usr/share/candela/web` and set `CANDELA_WEB_DIR=/usr/share/candela/web`. The Docker image does the same and also writes `.br`/`.gz` copies of the text files, which the server then sends to browsers that accept them.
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

## Own domain (web app and API on one origin)

The recommended setup: everything on your own server at `https://example.com`. The server serves the web app at `/`, the API under `/api/v1` and the WebSocket, all on one origin, so no CORS is involved and passkeys belong to your domain. Caddy in front gets the certificate.

1. **DNS** at your registrar:
   - `example.com` → `A <your public IPv4>` (plus `AAAA <IPv6>` if the server is reachable over IPv6).
   - Optional: `www.example.com` → `CNAME example.com`; Caddy then gets a certificate for it too and redirects it to `https://example.com` (`CANDELA_REDIRECT_HOST` below).
   - **Dynamic IP?** The apex cannot be a `CNAME`. Use your DNS provider's own dynamic-DNS updates for the `A` record, or put Candela on a subdomain instead (`candela.example.com` → `CNAME <name>.duckdns.org`, with `CANDELA_HOST=candela.example.com`, `DUCKDNS_HOST=<name>.duckdns.org` and the `duckdns` profile; see [Free subdomain](#free-subdomain-duckdns--lets-encrypt)). With a static IP, skip DuckDNS entirely.
2. **Router:** forward TCP ports **80 and 443** (and UDP 443 for HTTP/3, optional) to the server machine and give it a fixed LAN address (DHCP reservation). Port 80 must stay open: Let's Encrypt checks the name over it, and Caddy redirects it to HTTPS. Behind carrier-grade NAT port forwarding cannot work (see [Free subdomain](#free-subdomain-duckdns--lets-encrypt)).
3. **`deploy/.env`** (the rest as in [Option A](#option-a-docker-compose-recommended)):
   ```bash
   CANDELA_HOST=example.com
   CANDELA_PUBLIC_URL=https://example.com
   # optional, with the www record above:
   CANDELA_REDIRECT_HOST=www.example.com
   CANDELA_TRUST_PROXY=true
   # Leave CANDELA_WEB_URL, CANDELA_WEBAUTHN_RP_ID and CANDELA_WEBAUTHN_ORIGINS unset: they
   # default to https://example.com and example.com.
   # Only if the GitHub Pages copy of the app should reach this server too (spare client):
   # CANDELA_CORS_ORIGINS=https://<user>.github.io
   ```
4. **Start:**
   ```bash
   docker compose --profile caddy up -d
   docker compose logs -f caddy server
   curl https://example.com/healthz
   ```
   Then open `https://example.com/` and create the first account. On a phone, add it to the home screen to install the app (Web Push works from the installed app on iOS).

**Passkeys** use the RP ID `example.com`: they work in the web app on `https://example.com` and on the native apps' sign-in page (`https://example.com/api/v1/auth/native/passkey`). Decide on the domain before users create passkeys: moving to another domain later makes them unusable (passwords keep working).

**The GitHub Pages copy as a spare client.** The same web app is also published at `https://<user>.github.io/candela/` (see [Using the hosted web app on GitHub Pages](#using-the-hosted-web-app-on-github-pages)). With `CANDELA_CORS_ORIGINS=https://<user>.github.io` it can reach this server: users enter `example.com` under **Server** on its sign-in screen. **Passwords work there, passkeys do not**: they belong to `example.com`, and browsers refuse them on `github.io`. Links in emails and notifications keep pointing at `https://example.com`. Without that variable the Pages copy cannot talk to this server, which is fine if you don't need it. The other way round does not work: the app served by this server only talks to this server (its Content Security Policy allows no other API origin) and has no Server field, so use the Pages copy to reach a different Candela server.

**When the server is down** (machine off, internet down, certificate problem), an app that was opened before still starts: its service worker keeps the app shell, the chart engine (WASM) and the icons in the browser's cache and answers page loads from there. The app then shows it is offline and the sign-in check says the server cannot be reached; charts, quotes, paper trading and alerts need the server and come back when it does (alerts are evaluated on the server, so none fire while it is down). A device that never opened the app cannot load it while the server is down. After an update the server sends the new `index.html` and `sw.js` uncached, so open apps show "New version available · Reload".

**How the server serves the app:** files under `/assets/` (named by content hash) are cached by browsers for a year; `index.html`, `sw.js`, `manifest.webmanifest` and the icons are revalidated on every load, so an update is seen at once. Unknown paths that are pages (`/verify-email`, `/settings/security`, …) get `index.html`; `/api/…` and `/healthz` never do. The pages carry a Content Security Policy (scripts and WebAssembly from this origin only, `connect-src` this origin and its WebSocket) plus `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer`; Caddy adds HSTS.

## Free subdomain (DuckDNS + Let's Encrypt)

No domain? A DuckDNS subdomain works, with the server (and the web app it serves) on a machine at home:

1. Sign in at [duckdns.org](https://www.duckdns.org), create a subdomain (e.g. `candela-demo`) and copy your token.
2. In the router, forward TCP ports **80 and 443** (and UDP 443 for HTTP/3, optional) to the machine running Docker, and give that machine a fixed LAN address (DHCP reservation). Port 80 must stay open: Let's Encrypt uses it to check the name and Caddy redirects it to HTTPS. If your ISP puts you behind carrier-grade NAT (the router's WAN address is not your public IP), port forwarding cannot work; you need a public IPv4 address from the ISP or a VPS.
3. In `deploy/.env`:
   ```bash
   CANDELA_PUBLIC_URL=https://candela-demo.duckdns.org
   CANDELA_HOST=candela-demo.duckdns.org
   DUCKDNS_TOKEN=<your token>
   CANDELA_TRUST_PROXY=true
   ```
4. Start everything with both profiles:
   ```bash
   docker compose --profile caddy --profile duckdns up -d
   docker compose logs duckdns caddy
   ```
   The `duckdns` container (plain `alpine`, a `wget` loop) sends the current public IP to DuckDNS every 5 minutes and logs DuckDNS's answer (`OK` or `KO`) when it changes, never the token. It updates `CANDELA_HOST`, or `DUCKDNS_HOST` when that is set (your own name `CNAME`d to the DuckDNS one). Caddy obtains the certificate on the first start; `curl https://candela-demo.duckdns.org/healthz` should answer, and `https://candela-demo.duckdns.org/` opens the web app.

Notes: some routers do not support "hairpin NAT", so the name may not work from inside your own network (use mobile data to test, or a local DNS override). Keep the `caddy_data` volume: it holds the certificates and the ACME account (Let's Encrypt limits how often a name may get new certificates). The DuckDNS token can change your subdomain's address: treat it like a password (it is in `.env`, which is never committed).

## Custom domain (web app on the apex, server on `api.`)

An alternative to [Own domain](#own-domain-web-app-and-api-on-one-origin): the web app on GitHub Pages at the apex `https://example.com` and the server at `https://api.example.com` through the Caddy profile. Passkeys then work everywhere too, native apps included, but the app depends on GitHub Pages and the API needs CORS. Set `CANDELA_WEB_DIR=` (empty) so the server does not serve its own copy on `api.example.com`.

1. **DNS records** at your registrar:
   - `api` → `CNAME <name>.duckdns.org` when the server is at home on a dynamic IP: the DuckDNS updater from [Free subdomain](#free-subdomain-duckdns--lets-encrypt) (with `DUCKDNS_HOST=<name>.duckdns.org`) keeps the address current and the CNAME follows it. With a static IP, use `api` → `A <your IP>` (plus `AAAA` for IPv6) and skip the `duckdns` profile.
   - The apex for GitHub Pages: the `A`/`AAAA` records (or `ALIAS`/`ANAME`) and the custom domain setting from GitHub's "Managing a custom domain for your GitHub Pages site" guide. That is configured on the web app's repository, not here.
2. **Router:** forward TCP 80 and 443 to the server machine, as in [Free subdomain](#free-subdomain-duckdns--lets-encrypt). Caddy gets the Let's Encrypt certificate for `api.example.com` over port 80; the CNAME does not matter to it.
3. **`deploy/.env`:**
   ```bash
   CANDELA_HOST=api.example.com
   CANDELA_PUBLIC_URL=https://api.example.com
   CANDELA_CORS_ORIGINS=https://example.com
   CANDELA_WEB_URL=https://example.com
   CANDELA_WEBAUTHN_RP_ID=example.com
   CANDELA_WEBAUTHN_ORIGINS=https://example.com,https://api.example.com
   CANDELA_TRUST_PROXY=true
   CANDELA_WEB_DIR=
   # only with the CNAME to DuckDNS:
   DUCKDNS_HOST=<name>.duckdns.org
   DUCKDNS_TOKEN=<your token>
   ```
4. **Start:** `docker compose --profile caddy --profile duckdns up -d` (drop `--profile duckdns` with a static IP), then `curl https://api.example.com/healthz`.

Passkeys belong to `example.com` and work on both origins: in the web app on `https://example.com`, and on the native apps' sign-in page (`/api/v1/auth/native/passkey`), which runs on `https://api.example.com`, a subdomain of the RP ID that is listed in `CANDELA_WEBAUTHN_ORIGINS`. So the limitation described for `github.io` below does not apply. Pick the RP ID before users create passkeys: changing it later makes them unusable.

## Web app on GitHub Pages

The main Candela is **https://candelatrade.online**: the owner's server, which serves the web app and the API on one origin (the [Own domain](#own-domain-web-app-and-api-on-one-origin) setup). `https://lofismusk.github.io/candela/` is only the **fallback copy** of the web app. It has no data of its own: it needs a running Candela server, `https://candelatrade.online` unless the user enters another one at sign-in. So it helps when the server's own copy of the app cannot be used, not when the server is down. It also follows `main`, so it can be newer than the server it talks to; features the server does not have yet then fail with an error.

To allow it as a fallback for your server, one line in `.env` is enough (this is how candelatrade.online runs):

```bash
CANDELA_CORS_ORIGINS=https://lofismusk.github.io
```

Links and passkeys then stay on your server's own address, and on the fallback copy users sign in with a password. Only if Pages should be the **main** web app of your server, because you have no address of your own to serve it from, set all four:

```bash
CANDELA_CORS_ORIGINS=https://lofismusk.github.io
CANDELA_WEB_URL=https://lofismusk.github.io/candela/
CANDELA_WEBAUTHN_RP_ID=lofismusk.github.io
CANDELA_WEBAUTHN_ORIGINS=https://lofismusk.github.io
```

- `CANDELA_CORS_ORIGINS`: exact origins (`scheme://host[:port]`, no path, no `*`), comma-separated, whose pages may call the API and open the WebSocket. Default: none, only pages on `CANDELA_PUBLIC_URL` itself. CORS uses no cookies (clients send bearer tokens), so no credentials are allowed. Add `http://localhost:5173` only while developing the web app. The WebSocket is not covered by CORS, so the server checks its `Origin` header against the same list plus the server's own origin; clients without `Origin` (native apps) are accepted.
- `CANDELA_WEB_URL`: base URL of the web app for every link the server generates (verification and reset emails, links in notifications); default `CANDELA_PUBLIC_URL`. Its origin must be the server's or one of `CANDELA_CORS_ORIGINS`.
- `CANDELA_WEBAUTHN_RP_ID` and `CANDELA_WEBAUTHN_ORIGINS`: passkeys belong to an RP ID and only work on the listed origins, which must be the RP ID or its subdomains. Default: the host and origin of `CANDELA_PUBLIC_URL`. `github.io` is on the Public Suffix List, so the RP ID must be the full `lofismusk.github.io`. **Decide before users create passkeys:** changing the RP ID later makes every existing passkey unusable (passwords keep working).
- **Known limitation:** with the Pages RP ID, passkey sign-in in the native apps does not work, because their sign-in page (`/api/v1/auth/native/passkey`) is served from your server's own origin, which is not on `lofismusk.github.io` (the server logs a warning at startup). Native apps can still sign in with a password. Two setups avoid this: a [custom domain](#custom-domain-web-app-on-the-apex-server-on-api) with the web app and the server under one domain, or the web app served on your server's origin (leave the four variables empty and everything uses `CANDELA_PUBLIC_URL`).

The server checks these values at startup like every other variable (e.g. an origin with a path, a `CANDELA_WEB_URL` whose origin is not allowed, or a WebAuthn origin outside the RP ID).

## Web app routes used in emails

Emails link to `<CANDELA_WEB_URL>/verify-email#token=…` and `<CANDELA_WEB_URL>/reset-password#token=…` (`CANDELA_WEB_URL` defaults to `CANDELA_PUBLIC_URL`; routes are appended to it, so a base with a path keeps it). The token sits in the URL fragment, so it never reaches the server or proxy access logs. The server answers these routes with the web app it serves (`CANDELA_WEB_DIR`); for a web app elsewhere, set the variables in [Web app on GitHub Pages](#web-app-on-github-pages).

## Logos

The watchlist and the symbol search show logos of coins and companies. Coin logos (and company logos, with a logo.dev key) are fetched by the server and kept in `$CANDELA_DATA_DIR/logos`. Other logos of stocks, currencies and commodities are loaded by your users' browsers **straight from Elbstream**, unless you switch that off. Sources and terms: [data-providers.md](data-providers.md#logos).

- **Coins** work without any setup (web3icons through `cdn.jsdelivr.net`).
- **Stocks, ETFs, currency pairs and commodities** work without any setup too, through [Elbstream](https://elbstream.com/logos). Its free plan does not allow a copy on your server, so browsers contact `api.elbstream.com` themselves: Elbstream sees your users' IP addresses and the tickers on their screens. The app shows the link "Logos by Elbstream" with them, which is a condition of the plan. Their terms say "intended for business customers only"; read [the open risks](data-providers.md#elbstream) before you run a public or commercial server.
- `CANDELA_ELBSTREAM_LOGOS=false` switches off only Elbstream: no browser contacts it, and the page's Content-Security-Policy forbids it.
- **Stocks and ETFs from your own server** need a free key, and then come before Elbstream: create an account at [logo.dev](https://www.logo.dev), copy the **secret** key (`sk_…`, not the publishable `pk_…`) from [its dashboard](https://www.logo.dev/dashboard/api-keys) and set `CANDELA_LOGO_DEV_SECRET_KEY`. The free plan covers about 250 new logos a month. The key stays on the server: it is never logged and never part of an answer. Commercial use of the free plan requires attribution.
- `CANDELA_LOGO_CACHE_SIZE` (default `50MiB`): when the cache is full, the logos unused for longest go. A logo is a few KB and is fetched again after 90 days, a missing one after 7.
- `CANDELA_LOGOS=false` switches all logos off, Elbstream included: neither the server nor a browser contacts any of the services.

web3icons' host and logo.dev see your server's address and the ticker of a coin or company, nothing about users. A server without internet access keeps working, with letters instead of its own logos. With a firewall for outgoing traffic, allow HTTPS to `cdn.jsdelivr.net`, `api.logo.dev` and `img.logo.dev`.

## Event calendar

The calendar shows economic releases and central bank meetings to everyone, without any setup. The server reads the public calendars of the Federal Reserve, BEA and Eurostat about once a day and keeps the last copy in `$CANDELA_DATA_DIR/calendar`. Sources and terms: [data-providers.md](data-providers.md#event-calendar).

- `CANDELA_CALENDAR_SOURCES=false`: the server contacts none of the three. The dates that are part of the server (BLS, FOMC and ECB) stay.
- **Update the server at least once a year.** BLS, FOMC and ECB dates come with it and end; the server logs a warning 60 days before, and the calendar shows a note.
- **Company earnings** need each user's own free [Finnhub](https://finnhub.io/register) key (Settings → Data providers). There is no server-wide key.

With a firewall for outgoing traffic, allow HTTPS to `www.federalreserve.gov`, `apps.bea.gov`, `ec.europa.eu` and, for earnings, `finnhub.io`.

## Backups

Back up three things together:

- the PostgreSQL database (`pg_dump`);
- the journal attachments: `$CANDELA_DATA_DIR/attachments` (the `data` volume with Docker Compose, `/var/lib/candela/data` with systemd), e.g. `docker run --rm -v candela_data:/data -v "$PWD":/backup alpine tar czf /backup/candela-data.tgz -C /data .`;
- the `CANDELA_SECRET_KEY`.

Cached logos (`$CANDELA_DATA_DIR/logos`) need no backup: the server fetches them again. They are in the archive above; add `--exclude ./logos` to leave them out. The same goes for the public calendars in `$CANDELA_DATA_DIR/calendar`.

Take the database dump and the attachments copy at about the same time. If they drift apart after a restore, nothing breaks: files without a database row are removed by the server's hourly sweep (once they are an hour old), and an attachment whose file is missing answers `404`.

## Automatic updates

Optional, for the Docker Compose setup. A small extra container, `updater`, looks at `main` on GitHub every 5 minutes. When there is a new commit **and its CI is green**, it builds the image on your machine from a clean checkout, dumps the database and replaces the `server` container; nothing else in the stack is touched. If the new version does not work, the old one comes back. GitHub needs no access to your machine: no SSH key, no open port, no token.

You run `main`, not releases. For releases only, leave this off and update by hand.

**Security.** The updater holds the Docker socket, and whoever controls that socket controls everything the Docker daemon can do. With a system-wide Docker that is root on the machine. So give Candela a [rootless Docker under a user of its own](#rootless-docker-for-candela): then the socket reaches only Candela's containers and that user's files. You also trust everyone who can merge into `main`, because their code is built and run without asking you. The container itself has no published ports, no capabilities and a read-only root filesystem, and mounts the deploy directory read-only.

### Setup

A build needs several GB of disk space (images and build cache) and the memory to compile Rust. The first one compiles everything and takes a while (10 minutes and more on a small machine); later ones reuse the compiled dependencies from Docker's build cache and only compile Candela itself. The running version stays up meanwhile. You also need `deploy/updater/` next to your `docker-compose.yml` (it is there if you cloned the repository). Run everything in the deploy directory, with the stack running.

1. Give the image that runs now the tag the updater works with:
   ```bash
   docker tag "$(docker inspect -f '{{.Image}}' "$(docker compose ps -q server)")" ghcr.io/lofismusk/candela-server:deployed
   ```
2. In `.env`, set (the other settings are explained in `.env.example`):
   ```bash
   CANDELA_VERSION=deployed
   CANDELA_DEPLOY_DIR=/home/candela/candela/deploy             # this directory
   CANDELA_UPDATER_DOCKER_SOCK=/run/user/<uid>/docker.sock     # rootless: the uid of the user
   CANDELA_UPDATER_NTFY_URL=https://ntfy.sh/<long random name> # optional: messages about updates
   ```
   With a system-wide Docker, leave out `CANDELA_UPDATER_DOCKER_SOCK` and set `CANDELA_UPDATER_USER=<your uid>:<gid of the docker group>` instead (`id -u`, `getent group docker`), so that the updater can read `.env` and write the dumps.
3. Create the directory for the dumps and start:
   ```bash
   mkdir -p backups
   docker compose --profile updater up -d --build
   docker compose logs -f updater
   ```

The first poll builds and deploys the newest green commit, because the updater does not know which commit your image was made from. **A new, empty installation** needs no image from the registry: skip step 1, start `docker compose --profile updater up -d --build db updater`, then run `docker compose exec updater candela-deploy deploy main` and, when it is done, `docker compose --profile updater up -d` with your other profiles.

Good to know:

- `deployed` is a tag that exists only on your machine. A plain `docker compose up -d` keeps the version that runs. `docker compose pull` finds no such tag in the registry and reports an error for `server`; pull the others by name (`docker compose pull db caddy`), or put `pull_policy: never` for `server` into your `docker-compose.override.yml`.
- One stack per Docker daemon: a second stack with an updater would share the `deployed` tag. Give it another image name in its override file if you need one.
- An override file, another project name (`COMPOSE_PROJECT_NAME` in `.env` or `-p`) and extra `-f` files are honoured. Variables must be in `.env`: the updater does not see the environment of your shell. A deploy uses the `.env` and compose files as they are at that moment, so an edit you have not applied yet takes effect with it.
- The updater follows `CANDELA_UPDATER_REPO` and `CANDELA_UPDATER_BRANCH`, so a fork works too, if its CI has the checks in `CANDELA_UPDATER_CHECKS`.

### Commands

`docker compose exec updater candela-deploy <command>`:

| Command | What it does |
|---|---|
| `status` | what runs, what is waiting or failed, whether a rollback is possible |
| `check` | look for a new commit now |
| `deploy <commit>` | build and deploy this commit of `main` (`main` for the newest). Refuses when CI is not green; `--force` overrides that. A commit that is not the newest also pauses automatic updates |
| `rollback` | go back to the version before, and pause automatic updates. `--no-dump` skips the dump |
| `pause`, `resume` | stop and continue automatic updates. `pause` during a build stops it before the switch |

### What happens when something goes wrong

| Case | Result |
|---|---|
| CI is still running | wait, look again at the next polls |
| CI failed | skip the commit, one message; asked again every 30 minutes in case someone re-runs the job |
| The commit changes nothing in the image (documentation) | nothing |
| The build or the dump fails | nothing was changed; one message, the commit is not tried again |
| The new version crashes or does not answer `/healthz` within 2 minutes, the database was not migrated | the previous version comes back (users see a short interruption); the commit is not tried again |
| The same, but the new version already migrated the database | the previous server would refuse to start, so nothing is undone: updates pause and the message lists the steps below |
| The updater or the machine restarts in the middle | before the switch it starts over; after it, it finishes or undoes the deploy |
| GitHub is unreachable, `.env` has a mistake, … | try again at every poll; one message after 12 polls (an hour) |

A commit that failed is tried again only with `deploy <commit>`; a newer commit is tried as usual. Raw output of the last build, dump and compose call and the log of the last failed server are in the updater, under `/var/lib/candela-updater/logs` (e.g. `docker compose exec updater cat /var/lib/candela-updater/logs/build.log`).

### Rollback and dumps

Before every switch the updater writes a checked `pg_dump` to `deploy/backups/` (`CANDELA_UPDATER_BACKUP_DIR`) and keeps its last 10 (`CANDELA_UPDATER_KEEP_DUMPS`); it never deletes files it did not write. These dumps protect you from a bad update, not from a broken disk: they hold only the database and are on the same machine, so keep making [backups](#backups).

`rollback` changes only the server, not the data. It works as long as no migration ran since the previous version.

#### Going back after a migration

**This loses everything saved since the dump was made**, so prefer a fix on `main` and `deploy <commit>`. The message and `status` name the dump; in the deploy directory:

```bash
docker compose stop server
docker compose exec -T db pg_dump -Fc -U candela candela > before-restore.dump
docker compose exec -T db dropdb -U candela --force candela
docker compose exec -T db createdb -U candela -O candela candela
docker compose exec -T updater cat /backups/<dump> | docker compose exec -T db pg_restore -U candela -d candela --exit-on-error
docker compose exec updater candela-deploy rollback
```

`rollback` then sees that the database fits the previous version again. Afterwards `resume` continues with commits newer than the one that failed. `before-restore.dump` holds the newer data; delete it when you no longer need it.

### Updating the stack files

Changes to `docker-compose.yml`, `Caddyfile`, `.env.example` or the updater itself are never applied automatically. You get a message with the file names, and `status` lists them until your copies match. Take over the changes (`git pull`, or copy the files), then:

```bash
docker compose --profile updater up -d --build
```

Add your other profiles. After an edit that adds a network, run it soon: until then the updater does not deploy, because the server could end up on a network without the database.

### Disk space

The updater keeps the running and the previous image and the last 3 builds (`CANDELA_UPDATER_KEEP_IMAGES`), and removes only tags it made. The build cache makes builds fast and grows over time; when it is cleared, the next build is a full one again. Docker itself [clears](https://docs.docker.com/build/cache/garbage-collection/) compile caches that no build used for two days, unless they are small. `CANDELA_UPDATER_BUILD_CACHE_MAX=20GB` limits it after each deploy, but for everything this Docker daemon builds, not only Candela, so it is off by default.

### Rootless Docker for Candela

A user without `sudo` and outside the `docker` group runs a Docker daemon of its own ([Docker's guide](https://docs.docker.com/engine/security/rootless/)). In short, as root:

```bash
useradd --create-home --shell /bin/bash candela
apt install uidmap docker-ce-rootless-extras   # or your distribution's packages
loginctl enable-linger candela                 # keep it running without a login
```

Then as that user (`machinectl shell candela@`, not `su`, so that systemd's user session works):

```bash
mkdir -p ~/.config/docker ~/.config/systemd/user/docker.service.d
echo '{ "userland-proxy": false }' > ~/.config/docker/daemon.json
printf '[Service]\nEnvironment=DOCKER_IGNORE_BR_NETFILTER_ERROR=1\n' > ~/.config/systemd/user/docker.service.d/candela.conf
dockerd-rootless-setuptool.sh install
```

The socket is `/run/user/<uid>/docker.sock`. Checked with Docker 29.7 and RootlessKit 3:

- `"userland-proxy": false` keeps the real client addresses, which Candela needs for rate limiting, without a special network driver such as `pasta`.
- Docker then asks for the kernel module `br_netfilter`. `DOCKER_IGNORE_BR_NETFILTER_ERROR=1` avoids loading it on the host.
- **Firewall rules bound to Docker's bridge names do not apply.** Traffic of rootless containers leaves as ordinary processes of the user. To keep the containers away from your router or LAN, filter outgoing traffic by that user (e.g. nftables `meta skuid candela` in the `output` chain) and accept established connections first.
- Ports below 1024 need `net.ipv4.ip_unprivileged_port_start`, or let the router forward 80 and 443 to higher ports.

Volumes are not shared with a system-wide Docker. To move an existing stack, dump the database, copy the `data` volume and `.env` (`CANDELA_SECRET_KEY`!), and restore them in the new one before you switch over.

## Push notifications

Users pick their channels in Settings → Notifications; the client contract is in [api-notifications.md](api-notifications.md).

- **ntfy:** set `CANDELA_NTFY_URL` to the ntfy server the Candela server publishes to: the bundled one (`http://ntfy:80` with the compose profile), your own, or `https://ntfy.sh`. If users reach it under another address than the server does (the bundled one behind your proxy), set `CANDELA_NTFY_PUBLIC_URL` to that address (e.g. `https://ntfy.example.com`); it is the URL users add in the ntfy app. `CANDELA_NTFY_TOKEN` is an optional access token (`Authorization: Bearer`) for an ntfy server with access control. Each user gets a long random topic, shown in Settings with a "generate new topic" button. On iOS, users install the ntfy app. A self-hosted ntfy needs `upstream-base-url: https://ntfy.sh` for instant delivery to iOS (the compose file sets it). Without `CANDELA_NTFY_URL` the ntfy channel is unavailable.
- **Web Push (installed PWA) and UnifiedPush (Android):** these need a VAPID key pair. By default the server generates one on first use and stores it in the database (`push_vapid_keys`), encrypted with `CANDELA_SECRET_KEY`. To manage it yourself, set `CANDELA_VAPID_PRIVATE_KEY` (the raw P-256 private key, base64url, e.g. from `npx web-push generate-vapid-keys`); `CANDELA_VAPID_PUBLIC_KEY` is optional and only checked against it. `CANDELA_VAPID_SUBJECT` is the contact push services may use (`mailto:you@example.com` or an `https:` URL; default `CANDELA_PUBLIC_URL`). **Changing the key pair** (or `CANDELA_SECRET_KEY` while the server holds a stored pair) breaks every existing subscription: the apps subscribe again when they notice. If the stored pair cannot be decrypted, Web Push stops and the log says so; restore the old `CANDELA_SECRET_KEY`, or delete the row (`DELETE FROM push_vapid_keys;`) to start over with a new pair.
- **UnifiedPush distributors:** users install a distributor (e.g. the ntfy app, pointed at your ntfy server or ntfy.sh) and pick it in the Candela app; no extra server setup is needed.
- **Endpoint safety:** the server only sends to `https` endpoints on public addresses and never follows redirects, so a user cannot make it call into your network. The hosts in `CANDELA_NTFY_URL`/`CANDELA_NTFY_PUBLIC_URL` are exempt (a self-hosted ntfy as UnifiedPush distributor). For a LAN-only setup with other private distributors, `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS=true` turns the check off; only do that if you trust every user.
- **Email** is an opt-in channel per user (off by default, never a fallback) and uses the SMTP settings above.

## Databento (optional, paid history)

Candela can buy CME futures and US stock minute bars from [Databento](https://databento.com) for everyone on the server ([why and how](data-providers.md#databento-server-wide-history)). It is off unless you set a key:

- `CANDELA_DATABENTO_API_KEY`: your Databento API key (one for the whole server; users never see it). New Databento accounts come with free credit.
- `CANDELA_DATABENTO_MONTHLY_BUDGET_USD` (default `10`): the most the server spends per UTC calendar month. Each purchase is quoted first (free) and refused when it does not fit; users then see "Databento budget for this month used up". `0` allows only what is already cached.
- `CANDELA_DATABENTO_EQUITY_DATASET` (default `EQUS.MINI`): the dataset for US stocks, e.g. `XNAS.ITCH` for Nasdaq-only history back to 2018.
- `CANDELA_ADMINS`: comma-separated usernames who see the month-to-date spend in Settings → Account. Every purchase is also a row in `databento_requests`.

Bought bars are cached in PostgreSQL forever (`bars_cache`, symbols `DATABENTO:*`): keep them in your backups, or the server buys them again.

## Using the hosted web app on GitHub Pages

The web app your own server serves is the normal way to use Candela. The fallback copy at **https://lofismusk.github.io/candela/** works with any Candela server that allows it: its Server field starts with `https://candelatrade.online`, and users of another server enter that address on the sign-in screen.

1. Give the server a public HTTPS address, e.g. a free DuckDNS subdomain: see [Free subdomain (DuckDNS + Let's Encrypt)](#free-subdomain-duckdns--lets-encrypt).
2. Allow the Pages site on the server (CORS for `https://lofismusk.github.io`; links and passkeys only if Pages is to be the main web app): see [Web app on GitHub Pages](#web-app-on-github-pages).
3. Open https://lofismusk.github.io/candela/, enter the server's address (`candela-demo.duckdns.org` is enough; `https://` is added) under **Server** and press **Connect**. The app checks `https://<server>/healthz` first and says what is wrong: not reachable or not allowing this site, not a Candela server, or no answer. The choice is remembered on this device (Settings → Account shows it). Changing it signs you out. Data kept on the device per server, such as unsynced drawings, stays with the server it belongs to.
4. On a phone, add the page to the home screen (iOS: Share → Add to Home Screen) to install it as an app; Web Push works from the installed app.

How it is published: `.github/workflows/pages.yml` builds the web app with the chart engine and the Server field (`VITE_SERVER_PICKER=true`; builds without it, such as the one in the server image, always use their own origin) on every push to `main` that touches `apps/web/`, `crates/` or the workflow (or by hand: Actions → "Web on GitHub Pages" → Run workflow), and deploys it. Settings → Pages → Source must be "GitHub Actions". To pre-fill the Server field, set the repository variable `CANDELA_DEFAULT_SERVER_URL` (Settings → Secrets and variables → Actions → Variables, e.g. `https://candela-demo.duckdns.org`) and run the workflow again; users can still change it. Without the variable, new visitors are asked for an address. Plain `http://` addresses only work for `localhost`: browsers block an https page from calling http servers.

**Custom domain.** To serve the web app from your own domain at the apex (`https://example.com/` instead of a subpath):

1. Set the repository variable `PAGES_BASE_PATH=/` (Settings → Secrets and variables → Actions → Variables; empty means `/<repo>/`) and run the workflow again, so the app, its service worker and manifest live at `/`.
2. Settings → Pages → Custom domain: enter `example.com`, save, and tick "Enforce HTTPS" once the certificate is issued.
3. At your DNS provider, point the apex at GitHub Pages: `A` records `185.199.108.153`, `185.199.109.153`, `185.199.110.153`, `185.199.111.153` and `AAAA` records `2606:50c0:8000::153`, `2606:50c0:8001::153`, `2606:50c0:8002::153`, `2606:50c0:8003::153` (optionally a `www` `CNAME` to `<user>.github.io`).
4. Verify the domain for your GitHub account (profile Settings → Pages → Add a domain, then the `TXT` record it shows), so nobody else can claim it for their Pages site.
5. On the server, use the new origin in the settings from [Web app on GitHub Pages](#web-app-on-github-pages): `CANDELA_CORS_ORIGINS=https://example.com`, `CANDELA_WEB_URL=https://example.com`, `CANDELA_WEBAUTHN_RP_ID=example.com`, `CANDELA_WEBAUTHN_ORIGINS=https://example.com`. The RP ID changes, so passkeys created on `<user>.github.io` stop working; switch before users create passkeys. Installed apps and stored server choices belong to the old address too, so users add the app to the home screen again.

A fork deploys to `https://<user>.github.io/<repo>/` the same way (the build takes the repository name as its path); use that origin in the server settings above.

The server serves the web app itself (the Docker image bundles it, `CANDELA_WEB_DIR`), so none of this is needed for using your own server: open its address and sign in. The Pages copy is for reaching a server that is not on the page's origin; see [Own domain](#own-domain-web-app-and-api-on-one-origin) for using it as a spare client.
