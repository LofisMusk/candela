# syntax=docker/dockerfile:1
# Automatic updates for the self-hosted stack: the `updater` service of
# ../docker-compose.yml. See "Automatic updates" in docs/self-hosting.md.
#
# docker:cli is Alpine with the Docker CLI and its compose and buildx plugins.
# There is no Docker daemon in here: the script talks to the host's socket.
FROM docker:29-cli
RUN apk add --no-cache bash ca-certificates coreutils curl flock git jq \
 && mkdir -p /var/lib/candela-updater /backups \
 && chmod 1777 /var/lib/candela-updater
# compose 5.8.1 leaves a changed network alone while services outside the call
# use it (5.5 did not); `compose up server` relies on that. If this fails, the
# base image is an old local copy: docker compose --profile updater build --pull
RUN v=$(docker compose version --short) && printf '5.8.1\n%s\n' "${v#v}" | sort -VC
COPY --chmod=755 candela-deploy /usr/local/bin/candela-deploy
# The root filesystem is read-only in the stack; only /tmp and the volumes are writable.
ENV HOME=/tmp DOCKER_CONFIG=/tmp/.docker DOCKER_HOST=unix:///var/run/docker.sock
WORKDIR /
ENTRYPOINT []
CMD ["candela-deploy", "loop"]
