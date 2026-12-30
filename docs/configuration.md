# Configuration reference

OpenLens needs **no setting** to run (D-014). Every variable below is optional. An empty `OPENLENS_PUBLIC_URL`, `OPENLENS_TRUSTED_PROXIES` or `OPENLENS_ALERT_TO` counts as not set. How to use them, with examples and permissions, is in [deploy/README.md](deploy/README.md#optional-settings-d-016).

The list is complete: `cargo xtask ci` fails when the server reads an `OPENLENS_*` variable that is not here. The command line tools document their own.

## Server and sign-in

| Variable | Default | What it changes | Decision |
| --- | --- | --- | --- |
| `OPENLENS_ADDR` | `0.0.0.0:8686` | Address and port of the server. | D-014 |
| `OPENLENS_DATA_DIR` | `./data` (`/data` in the image) | Where events, replays, `meta.db` and the key files live. | D-014 |
| `OPENLENS_PUBLIC_URL` | `SERVICE_URL_OPENLENS` when the platform sets it, else `http://localhost:8686` | The URL in login links, emails and links back to OpenLens. | D-014 |
| `OPENLENS_TRUSTED_PROXIES` | loopback and the networks the host is attached to | Reverse proxies whose `X-Forwarded-For`, `X-Real-IP`, `X-Forwarded-Host` and `X-Forwarded-Proto` are read: addresses or CIDR ranges, comma-separated. Loopback always counts. Set it when the proxy is on another network (a Kubernetes Ingress: the pod CIDR). | D-125 |
| `OPENLENS_ADMIN_TOKEN` | generated at first start, with a one-hour owner link in `<data>/owner-link.txt` (`openlens owner-link` prints it, D-144) | Your own admin token, at least 32 characters (a shorter one stops the start). It always works on the login page. | D-014, D-141 |
| `OPENLENS_PASSWORD_LOGIN` | on | `off` turns email + password sign-in off (SSO-only installs). | D-014 |
| `OPENLENS_PROJECT_KEY` | none | Creates a project `default` with this capture key at start when there is no project yet (CI, demos). | D-014 |
| `OPENLENS_OIDC_ISSUER` | none (SSO off) | OpenID Connect issuer. All three OIDC variables are needed. | D-016 |
| `OPENLENS_OIDC_CLIENT_ID` | none | OpenID Connect client id. | D-016 |
| `OPENLENS_OIDC_CLIENT_SECRET` | none | OpenID Connect client secret. | D-016 |
| `OPENLENS_SECRET_KEY` | a key file `.secret.key` in the data directory | 64 hex characters that seal stored secrets (S3 secret, authenticator-app factors). Keep it when you restore a backup. | D-014 |
| `OPENLENS_UPDATE_CHECK` | on | `off` disables the daily check for a newer release. | D-014 |

## Integrations

| Variable | Default | What it changes | Decision |
| --- | --- | --- | --- |
| `OPENLENS_GITHUB_TOKEN` | none (or the token saved in Settings) | Reads whether recorded issues are closed and comments the finding on them, reads release notes from pull requests, and writes the finding on a release back. OpenLens opens no issue (D-166). | D-016 |
| `OPENLENS_LLM_PROVIDER` | `anthropic` when an API key is set, else off | `anthropic` or `openai-compatible`: turns **Ask** on. | D-016 |
| `OPENLENS_LLM_BASE_URL` | the provider's own URL | Base URL of an OpenAI-compatible endpoint (LiteLLM, Ollama). | D-016 |
| `OPENLENS_LLM_API_KEY` | none | The provider's API key. | D-016 |
| `OPENLENS_LLM_MODEL` | `claude-opus-5-5` for Anthropic | The model Ask uses. | D-016 |
| `OPENLENS_LLM_FAST_MODEL` | the model above | A cheaper model for short tasks. | D-016 |
| `OPENLENS_LLM_DAILY_TOKENS` | `400000` per project | Tokens Ask and feedback themes may use per project and day. | D-016 |
| `OPENLENS_GEOIP_DB` | the country file shipped in the image, else `dbip-country-lite.mmdb.gz` in the data directory | Path of the DB-IP country file used for the Audience page. | D-016 |

## Email and alerts

| Variable | Default | What it changes | Decision |
| --- | --- | --- | --- |
| `OPENLENS_SMTP_URL` | none (no email) | `smtps://user:pass@host:465` or `smtp://…` (STARTTLS): turns the digest, alert emails and login links on. | D-016 |
| `OPENLENS_DIGEST_TO` | none | Comma-separated addresses that get the Monday digest of every project. Each person can also ask for it on a project's *Digest* page. | D-016, D-436 |
| `OPENLENS_DIGEST_FROM` | the first address of `OPENLENS_DIGEST_TO` | The sender address. Set it when `OPENLENS_DIGEST_TO` is empty: without it no digest goes out. | D-016 |
| `OPENLENS_ALERT_TO` | the digest list, else the admins | Recipients of alert emails. | D-016 |

## Storage

| Variable | Default | What it changes | Decision |
| --- | --- | --- | --- |
| `OPENLENS_DISK_BUDGET` | 80 % of the volume minus other files | A share (`40%`) or bytes (`500GB`) OpenLens may use; recordings kept a day follow it. Retention stays fixed. | D-088 |
| `OPENLENS_S3_BUCKET` | none (no S3 copy) | Bucket of the second copy. The bucket and both keys are needed. | D-016 |
| `OPENLENS_S3_ACCESS_KEY_ID` | none | S3 access key id. | D-016 |
| `OPENLENS_S3_SECRET_ACCESS_KEY` | none | S3 secret key. | D-016 |
| `OPENLENS_S3_REGION` | `us-east-1` | S3 region. | D-016 |
| `OPENLENS_S3_ENDPOINT` | AWS | Endpoint of a non-AWS store (R2, MinIO, Garage), path-style. | D-016 |
| `OPENLENS_S3_PREFIX` | none | Prefix under which objects are written. | D-016 |
| `OPENLENS_S3_COLD` | off | `on` lets event days older than 120 days leave the disk once S3 holds them, verified. | D-031, D-032 |
