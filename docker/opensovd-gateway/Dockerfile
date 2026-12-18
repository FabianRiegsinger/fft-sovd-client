# Eclipse OpenSOVD gateway with mock entities, built from source at a pinned
# commit. Used by the sovd-client integration tests.
#
#   docker build -t fft-sovd-client/opensovd-gateway docker/opensovd-gateway
#   docker run --rm -p 7690:7690 fft-sovd-client/opensovd-gateway
#
# The upstream image ghcr.io/eclipse-opensovd/opensovd-gateway works the same
# way (`docker run -p 7690:7690 ghcr.io/eclipse-opensovd/opensovd-gateway --mock`);
# this file exists for networks that cannot pull from ghcr.io and to pin the
# exact server version the tests ran against.

ARG OPENSOVD_REV=07152d027465918f88df97810815b0f79cf6f1d1

FROM rust:1.100-trixie AS build
ARG OPENSOVD_REV
WORKDIR /src
RUN git init -q opensovd-core && cd opensovd-core \
 && git fetch -q --depth 1 https://github.com/eclipse-opensovd/opensovd-core "${OPENSOVD_REV}" \
 && git checkout -q FETCH_HEAD
WORKDIR /src/opensovd-core
RUN cargo build --release --locked -p opensovd-gateway

FROM debian:trixie-slim
COPY --from=build /src/opensovd-core/target/release/opensovd-gateway /usr/local/bin/opensovd-gateway
EXPOSE 7690
ENV SOVD_URL=http://0.0.0.0:7690/sovd
ENTRYPOINT ["/usr/local/bin/opensovd-gateway"]
CMD ["--mock"]
