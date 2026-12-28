# Configuration reference

OpenLens needs **no setting** to run (D-014): every variable below is optional, and each has a fixed default. This page lists the whole optional surface in one place. How to use them in a deployment, with examples, is in [deploy/README.md](deploy/README.md).

`cargo xtask env-docs` (part of `cargo xtask ci`) fails when the server reads an `OPENLENS_*` variable that is not named on this page, so the list stays complete (#697). The command line tools read their own variables, documented with the CLI.

## Server and sign-in

| Variable | Default | What it changes | Decision |
| --- | --- | --- | --- |
| `OPENLENS_ADDR` | `0.0.0.0:8686` | Address and port the server listens on. | D-014 |
| `OPENLENS_DATA_DIR` | `./data` (`/data` in the image) | Where events, replays, `meta.db` and the key files live. | D-014 |
| `OPENLENS_PUBLIC_URL` | `SERVICE_URL_OPENLENS` (set by Coolify), else `http://localhost:8686` | The URL in login links, emails and links back to OpenLens. | D-014 |
| `OPENLENS_TRUSTED_PROXIES` | loopback and the networks the host is attached to | Reverse proxies whose `X-Forwarded-For`, `X-Real-IP`, `X-Forwarded-Host` and `X-Forwarded-Proto` are read: addresses or CIDR ranges, comma-separated. Loopback always counts. Set it when the proxy is on another network (a Kubernetes Ingress: the pod CIDR). | D-125 |
| `OPENLENS_ADMIN_TOKEN` | generated at first start, with a one-hour owner link in `<data>/owner-link.txt` (`openlens owner-link` prints it, D-144) | The admin token you choose yourself, at least 32 characters (a shorter one stops the start). It always works on the login page; wrong tokens count against the address's failure budget. | D-014, D-141 |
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
| `OPENLENS_GITHUB_TOKEN` | none (or the token saved in Settings) | Following the issues agents record (closed state, outcome comment), release notes from pull requests and the finding on a release written back to GitHub. OpenLens opens no issue (D-166). | D-016 |
| `OPENLENS_LLM_PROVIDER` | `anthropic` when an API key is set, else off | `anthropic` or `openai-compatible`: turns **Ask** on. | D-016 |
| `OPENLENS_LLM_BASE_URL` | the provider's own URL | Base URL of an OpenAI-compatible endpoint (LiteLLM, Ollama). | D-016 |
| `OPENLENS_LLM_API_KEY` | none | The provider's API key. | D-016 |
| `OPENLENS_LLM_MODEL` | `claude-opus-5-5` for Anthropic | The model Ask uses. | D-016 |
| `OPENLENS_LLM_FAST_MODEL` | the model above | A cheaper model for short tasks. | D-016 |
| `OPENLENS_LLM_DAILY_TOKENS` | `400000` per project | Tokens Ask may use per project and day. | D-016 |
| `OPENLENS_GEOIP_DB` | the country file shipped in the image, else `dbip-country-lite.mmdb.gz` in the data directory | Path of the DB-IP country file used for the Audience page. | D-016 |

## Email and alerts

| Variable | Default | What it changes | Decision |
| --- | --- | --- | --- |
| `OPENLENS_SMTP_URL` | none (no email) | `smtps://user:pass@host:465` or `smtp://…` (STARTTLS): turns the digest, alert emails and login links on. | D-016 |
| `OPENLENS_DIGEST_TO` | none (no weekly digest) | Comma-separated recipients of the Monday digest. | D-016 |
| `OPENLENS_DIGEST_FROM` | the first digest recipient | The sender address. | D-016 |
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
