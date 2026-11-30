# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
# Every base image is pinned by digest (#669); Renovate (docker:pinDigests)
# keeps the digests current, so the tag says what it is and the digest what
# is built.
# Dependencies are built in their own layer (cargo-chef), so a code-only
# change rebuilds in minutes, not the whole DataFusion tree.
FROM lukemathwalker/cargo-chef:latest-rust-1-slim-bookworm@sha256:c784743d0bc1411f21b2f942974f8845c0d94955ed4e6c702a561eb4dfc6fdf4 AS chef
WORKDIR /src

FROM chef AS plan
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
# jemalloc (#418) builds its C sources with make.
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends make > /dev/null && rm -rf /var/lib/apt/lists/*
COPY --from=plan /src/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked -p openlens -p openlens-cli \
 && mkdir -p /out/data
# Country lookups (#225): the free DB-IP Lite country file (CC BY 4.0), the
# release DB-IP's download page offers (this month's, or last month's until
# it is out). The page publishes the SHA-1 of the uncompressed file next to
# its link; the build fails when the download does not match it, or when the
# page shows no link or checksum (#669). GEOIP_MONTH (set by CI) changes the
# layer every month, so the monthly rebuild refreshes it. The binary itself
# still works without the file: countries stay unknown (CI checks that the
# image has it).
FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS geo
ARG GEOIP_MONTH=
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends curl ca-certificates > /dev/null \
 && echo "GeoIP refresh key: ${GEOIP_MONTH:-$(date -u +%Y-%m)}" \
 && mkdir -p /out \
 && curl -fsSL --retry 3 -o /tmp/page.html https://db-ip.com/db/download/ip-to-country-lite \
 && sed -n '/<dd>MMDB<\/dd>/,/\.mmdb\.gz/p' /tmp/page.html > /tmp/card.html \
 && url=$(grep -o 'https://download\.db-ip\.com/free/dbip-country-lite-[0-9]\{4\}-[0-9]\{2\}\.mmdb\.gz' /tmp/card.html | head -1) \
 && sha1=$(sed -n '/SHA1SUM/{n;p;}' /tmp/card.html | grep -o '[0-9a-f]\{40\}' | head -1) \
 && if [ -z "$url" ] || [ -z "$sha1" ]; then echo "DB-IP page: no MMDB link or SHA-1 found" >&2; exit 1; fi \
 && curl -fsSL --retry 3 -o /out/dbip-country-lite.mmdb.gz "$url" \
 && echo "$sha1  -" > /tmp/sha1 \
 && gunzip -c /out/dbip-country-lite.mmdb.gz | sha1sum -c /tmp/sha1 \
 && rm -f /tmp/page.html /tmp/card.html /tmp/sha1 \
 && ls -la /out

FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=build /src/target/release/openlens /src/target/release/openlens-cli /usr/local/bin/
COPY --from=geo /out /usr/share/openlens
# The image runs as nonroot (uid 65532): the data dir must be theirs, so a
# fresh named volume inherits the right owner.
COPY --from=build --chown=65532:65532 /out/data /data
ENV OPENLENS_ADDR=0.0.0.0:8686 \
    OPENLENS_DATA_DIR=/data
EXPOSE 8686
VOLUME ["/data"]
ENTRYPOINT ["/usr/local/bin/openlens"]
