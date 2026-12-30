# Deploy on Coolify

The general guide is [README.md](README.md): requirements, release channels, updates, backups and optional settings. This page covers what is specific to Coolify.

## Option A: template (image from GHCR)

1. In Coolify: **New Resource → Docker Compose (empty)**, then paste [`openlens-coolify.yaml`](https://github.com/Philippe-arnd/OpenLens/releases/latest/download/openlens-coolify.yaml) of the newest release.
2. Click **Deploy**. Coolify assigns a domain and generates the admin token, `SERVICE_PASSWORD_64_OPENLENSADMIN`, shown in the service's **Environment Variables** tab.
3. Open the domain, sign in with that token and create your admin account. Then follow **Get started** to connect your coding agent with its own token, and invite others from **Team**. An agent that has the token can also call `POST /api/login-links` and send you the link.

The template holds:

- **the volume** `openlens-data`, mounted on `/data`: all the data is there;
- **the health check**, `openlens healthcheck` every 15 seconds. Coolify reads it from the compose file, not from the Dockerfile;
- **the public URL**, which Coolify gives as `SERVICE_URL_OPENLENS`, so `OPENLENS_PUBLIC_URL` is not needed.

## Option B: build from the repository

**New Resource → Public Repository (or your fork through the GitHub App) → openlens → Build pack: Docker Compose → `/docker-compose.yml`**. This file has the health check too.

To choose the admin token, set `OPENLENS_ADMIN_TOKEN` in Coolify. Otherwise it is generated on first start: print the owner link, valid one hour, on the container's host with `docker exec <container> openlens owner-link`.

## Proxy

Coolify's Traefik is on a network the container is attached to, so OpenLens trusts its headers with no setting. To serve the SDK from an app's own domain ([ad blockers](../agents/wire.md#ad-blockers-proxy-through-the-apps-domain)), add the Traefik recipe to the proxy's dynamic configuration.

## Updates

**A restart does not pull the image again; a redeploy does.** Redeploy when the bottom of the pages says *Update available*, or call Coolify's deploy API from a cron job on any machine: `curl -fsS -H "Authorization: Bearer $TOKEN" "$URL"`. The URL is `https://<coolify>/api/v1/deploy?uuid=<service uuid>`, and the token needs the *deploy* ability.

The template follows the minor channel of its release (for example `:0.18`), so a redeploy brings fixes, never a behaviour change. A minor gets no security fix once the next one is out. To move to the next minor, read its **Changed** section in the [CHANGELOG](../../CHANGELOG.md), change the tag and redeploy. `:latest` takes every release. To go back, see [Updates](README.md#updates-without-anyone).

In this repository, `release.yml` calls the same API for each stable release, once the image has passed its tests, when the secrets `COOLIFY_DEPLOY_URL` and `COOLIFY_TOKEN` are set.

## Backups

From Coolify's terminal, or as a scheduled task on the service:

```sh
openlens backup --into /data/backups/daily --keep 7
```

Then copy the directory off the machine: a scheduled task with rsync or rclone, or the optional S3 copy.

## Settings

Set the [optional variables](README.md#optional-settings-d-016) in the service's **Environment Variables** tab.

## Apps you deploy with Coolify

- **Release name:** the server SDKs read `SOURCE_COMMIT`, which Coolify sets, and shorten it to 12 characters. Give the same name to the browser build.
- **Deploy hook:** paste the project's hook URL in Coolify's notifications, as a webhook ([wiring guide](../agents/wire.md), step 5c).
