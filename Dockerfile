# syntax=mirror.gcr.io/docker/dockerfile:1

FROM mirror.gcr.io/library/node:26-alpine AS build
WORKDIR /app

COPY package.json package-lock.json ./
COPY apps/web/package.json apps/web/
RUN --mount=type=cache,target=/root/.npm npm ci --prefer-offline --no-audit --no-fund

COPY apps/web apps/web
COPY shared shared
COPY vitest.config.ts ./
ARG CAPER_RELEASE_SHA=""
ENV CAPER_RELEASE_SHA=$CAPER_RELEASE_SHA
RUN npm run build:web

FROM mirror.gcr.io/library/node:26-alpine
WORKDIR /app

ENV NODE_ENV=production
ENV HOST=0.0.0.0
ENV PORT=3000

COPY --from=build --chown=node:node /app/apps/web/.output ./.output

USER node
EXPOSE 3000
CMD ["node", ".output/server/index.mjs"]
