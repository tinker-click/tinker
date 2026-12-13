# syntax=docker/dockerfile:1.7
#
# The GUN super node (gun-node/). Build from the repository root:
#
#   docker build -f deploy/containers/gun-node.Dockerfile -t tinker-gun .
#
# The node shares its rules with the apps (ui/js/data/shared-rules.js, gun-host.js), so the
# context is the repository; what is sent is listed in gun-node.Dockerfile.dockerignore.
# The files keep their places relative to each other, as in /opt/tinker-gun on a server.
#
# Compacting the store (src/compact.js) runs in this image too, with the node stopped:
#
#   docker compose stop gun
#   docker compose run --rm --entrypoint node gun src/compact.js
#   docker compose start gun

FROM node:22-bookworm-slim
WORKDIR /opt/tinker-gun/gun-node
COPY gun-node/package.json gun-node/package-lock.json ./
RUN npm ci --omit=dev && npm cache clean --force
COPY gun-node/src ./src
COPY ui/js/data/shared-rules.js ui/js/data/gun-host.js /opt/tinker-gun/ui/js/data/
RUN mkdir -p /var/lib/tinker-gun && chown node:node /var/lib/tinker-gun
# Both ports listen on every address of the container: only the relay is published, through
# nginx; the control API stays on the private network, behind its token.
ENV TINKER_GUN_DIR=/var/lib/tinker-gun \
    TINKER_GUN_PORT=8765 \
    TINKER_GUN_HOST=0.0.0.0 \
    TINKER_GUN_CONTROL_PORT=8766 \
    TINKER_GUN_CONTROL_HOST=0.0.0.0 \
    NODE_ENV=production
USER node
VOLUME /var/lib/tinker-gun
EXPOSE 8765 8766
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD node -e "fetch('http://127.0.0.1:8765/health').then(r=>process.exit(r.ok?0:1),()=>process.exit(1))"
ENTRYPOINT ["node", "src/main.js"]
