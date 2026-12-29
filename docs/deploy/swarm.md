# Deploy on Docker Swarm

The general guide is [README.md](README.md): requirements, release channels, backups and settings. The files are in [`deploy/swarm/`](../../deploy/swarm/): the stack `openlens.yaml`, and `openlens-swarm-update`, which moves it to the image behind its channel tag, from cron.

OpenLens keeps its data on one local volume and is its only writer, so the stack runs **one replica on one node**, which you pick with a label. Swarm brings the restart policy, the memory limit and rolled-back updates; it does not bring a second copy of the data (see [Backups](README.md#backups)).

## Run

```sh
# The stack of the newest release, on its minor channel (attached to every release).
curl -fsSL -o openlens.yaml https://github.com/Philippe-arnd/OpenLens/releases/latest/download/openlens-swarm.yaml
# Edit OPENLENS_PUBLIC_URL. The 1 GiB memory limit covers about 4 M events in 90 days.
docker node update --label-add openlens=data <node>
docker stack deploy -c openlens.yaml openlens
docker exec $(docker ps -q -f name=openlens_openlens) openlens owner-link   # on the labelled node, first start: a single-use owner link, valid 1 hour
```

The stack publishes port 8686 on the labelled node itself (`mode: host`), not through the routing mesh, so OpenLens sees the client's address: put your reverse proxy with HTTPS in front, pointed at that node ([docker.md](docker.md#https-and-reverse-proxy)) and keep the port closed to the outside. The image runs on `linux/amd64` and `linux/arm64` nodes.

What the stack sets:

- **One task at a time:** an update stops the old task before it starts the new one (`order: stop-first`), since two processes must never write the same data.
- **Rolled back by Swarm:** if the new task fails during an update, Swarm goes back to the previous image (`failure_action: rollback`).
- **A long first start:** the healthcheck has a 15-minute start period, because a new version first copies the data to `backups/upgrade/` before it answers. Failed checks before the first success do not count.
- **Memory:** a 1 GiB limit, which covers about 4 M events in 90 days ([requirements](README.md#requirements)).

## Updates

The stack follows a channel: a minor such as `:0.19` (patches only, and no security fix once the next minor is out) or `:latest`, never `:edge`. Swarm pins the image to its digest at deploy time and does not look at the tag again by itself. `openlens-swarm-update` asks GHCR for the digest behind the tag of the stack file and deploys the stack again when it is a new one. With [cosign](https://docs.sigstore.dev/cosign/system_config/installation/) installed, it checks the image signature first ([Verify what you run](README.md#verify-what-you-run)). On a manager node:

```sh
sudo curl -fsSL -o /usr/local/bin/openlens-swarm-update \
  https://raw.githubusercontent.com/Philippe-arnd/OpenLens/main/deploy/swarm/openlens-swarm-update
sudo chmod 755 /usr/local/bin/openlens-swarm-update
# crontab -e, daily at 04:17, with the stack file where you keep it:
17 4 * * * /usr/local/bin/openlens-swarm-update /srv/openlens/openlens.yaml
```

When the digest has not changed, nothing is deployed: after an edit of the stack file, deploy it by hand. When it has, Swarm replaces the task and rolls back if the new one fails. The script then exits with an error, so cron mails you, and remembers the digest in `.openlens-failed-digests` next to the stack file: later runs wait for the next image.

`docker stack deploy -c openlens.yaml openlens` in cron follows the tag too, but it deploys a rolled-back image again on every run, with a short stop each time, until a newer one is out. Do not use `docker service update --image` with the same tag: on current Docker it can leave the service without a digest, and from then on the same command changes nothing, so no new image ever arrives.

### Roll back

By hand: `docker service rollback openlens_openlens`, or `docker service update --image ghcr.io/philippe-arnd/openlens:vX.Y.Z openlens_openlens` for a given release.

If the previous release then refuses the data (*this data was written by OpenLens X (data format N)*), the newer release changed the data format. Scale the service to 0 (`docker service scale openlens_openlens=0`), put the upgrade backup back with the BusyBox recipe of [docker.md](docker.md#roll-back) on that node (with `-v openlens_openlens-data:/data` in place of `--volumes-from`), then scale back to 1.
