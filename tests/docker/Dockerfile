# Build on 22.04 (glibc 2.35), test on $BASE. The context is the repository root.
ARG BASE=ubuntu:22.04

FROM ubuntu:22.04 AS build
RUN apt-get update && apt-get install -y --no-install-recommends build-essential ca-certificates curl
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.95.0
ENV PATH=/root/.cargo/bin:$PATH
WORKDIR /src
COPY scripts scripts
RUN scripts/fetch-pdfium.sh linux-x64
COPY . .
RUN cargo test --locked && cargo build --locked --release --example print_proto

FROM ${BASE}
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    cups cups-client cups-filters cups-ipp-utils printer-driver-cups-pdf ghostscript poppler-utils avahi-daemon dbus
RUN useradd -m tester
# The program looks for PDFium next to its own executable.
COPY --from=build /src/target/release/examples/print_proto /src/pdfium/linux-x64/lib/libpdfium.so /app/
COPY tests/docker/test.sh /app/
ENTRYPOINT ["/app/test.sh"]
