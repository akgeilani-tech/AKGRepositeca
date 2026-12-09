FROM debian:testing

ENV DEBIAN_FRONTEND=noninteractive
ENV PATH=/home/akram/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    pkg-config \
    libwebkit2gtk-4.1-dev \
    libgtk-3-dev \
    libsoup-3.0-dev \
    libjavascriptcoregtk-4.1-dev \
    librsvg2-dev \
    libayatana-appindicator3-dev \
    libxdo-dev \
    libssl-dev \
    libdbus-1-dev \
    patchelf \
    file \
    curl \
    ca-certificates \
    git \
    zip \
    unzip \
    xz-utils \
    nodejs \
    npm \
    rpm \
    flatpak \
    flatpak-builder \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /work

CMD ["bash"]
