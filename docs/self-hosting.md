# Self-Hosting Teff

Teff runs as a stateless OAuth and GitHub API proxy. The server stores no user records, drafts, publication journals, or Git clones. Unpublished documents stay in each user's browser (`IndexedDB`). Encrypted credentials live in `HttpOnly`, `Secure` browser cookies.

The same digest-pinned container image serves official and independent instances. There is no official-only mode or central account dependency.

## 1. Register a GitHub App

Create a GitHub App in your account or organization:

- **Callback URL:** `https://<YOUR_HOST>/auth/github/callback`
- **Setup URL:** `https://<YOUR_HOST>/`
- **Request user authorization (OAuth) during installation:** disabled
- **Expire user authorization tokens:** enabled
- **Webhooks:** disabled (uncheck Active)
- **Repository permissions:**
  - Contents: Read and write
  - Metadata: Read-only
  - Pull requests: Read and write
- Do **not** request Administration, Workflows, or private-email permissions.
- No GitHub App private key is required.
- Install scope: **Any account** to serve external repositories, or **Only on this account** for single-owner deployments.

Record the **Client ID**, **App slug** (lowercase `[a-z0-9-]+`), and generate a **Client Secret**.

## 2. Prepare Secrets

The container runs as UID/GID `65532:65532` with a read-only root filesystem. Secret files must be readable by UID/GID `65532`.

```sh
mkdir -p deploy/secrets
printf '%s' 'YOUR_GITHUB_CLIENT_SECRET' > deploy/secrets/github_client_secret
docker run --rm "$TEFF_IMAGE" generate-key > deploy/secrets/cookie_key
sudo chown 65532:65532 deploy/secrets/github_client_secret deploy/secrets/cookie_key
chmod 0400 deploy/secrets/github_client_secret deploy/secrets/cookie_key
```

Verify configuration before starting:

```sh
docker run --rm \
  -e TEFF_PUBLIC_URL="https://teff.example.org" \
  -e TEFF_GITHUB_CLIENT_ID="$TEFF_GITHUB_CLIENT_ID" \
  -e TEFF_GITHUB_APP_SLUG="$TEFF_GITHUB_APP_SLUG" \
  -e TEFF_GITHUB_CLIENT_SECRET_FILE=/run/secrets/github_client_secret \
  -e TEFF_COOKIE_KEY_FILE=/run/secrets/cookie_key \
  -v "$PWD/deploy/secrets/github_client_secret:/run/secrets/github_client_secret:ro" \
  -v "$PWD/deploy/secrets/cookie_key:/run/secrets/cookie_key:ro" \
  "$TEFF_IMAGE" check-config
```

## 3. Start with Docker Compose

```sh
cp deploy/.env.example deploy/.env
# Edit deploy/.env with TEFF_IMAGE digest, TEFF_PUBLIC_URL, TEFF_GITHUB_CLIENT_ID, and TEFF_GITHUB_APP_SLUG.
docker compose -f deploy/compose.yaml --env-file deploy/.env up -d
docker compose -f deploy/compose.yaml exec teff /usr/local/bin/teff-server healthcheck
```

`deploy/compose.yaml` binds `127.0.0.1:8080:8080`, mounts no data volume or tmpfs, drops all Linux capabilities, enforces `no-new-privileges:true`, disables core dumps, and prevents container swap (`mem_limit == memswap_limit`).

## 4. TLS Reverse Proxy (Caddy)

Disable access logging, swap, and core dumps on the TLS proxy host. Do not enable disk-backed proxy buffering or request capture.

```caddyfile
teff.example.org {
  log off
  reverse_proxy 127.0.0.1:8080
}
```

Deploy at the root origin only (no path prefix). Teff never infers `TEFF_PUBLIC_URL` from forwarding headers. Different instances require distinct hostnames because browser cookies do not isolate ports.

## 5. Operations, Backups, and Upgrades

- **No server draft backup:** Users own drafts in their browsers and export JSON bundles directly. Back up only instance configuration and secret files.
- **Replicas:** Multiple replicas can share one origin with identical configuration and keys. No sticky sessions or shared volumes are needed.
- **Cookie-key rotation:** Invalidates all active sessions for this instance (users sign in again) without renaming or deleting browser drafts.
- **Origin changes:** Changing `TEFF_PUBLIC_URL` changes the browser storage scope. Export drafts before moving origins.
- **Browser schema upgrades:** Compatible IndexedDB upgrades preserve drafts. A newer unsupported schema fails clearly instead of deleting stored data.
- **Live check:** Sign in at `https://<YOUR_HOST>/`, open a non-main branch of a disposable repository, edit, reload, restart the container, and publish a PR. Verify author, commit signature (GitHub web-commit signature), exact Markdown/footnotes, and PR state on GitHub.
