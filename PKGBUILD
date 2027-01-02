pkgname=firemix
pkgver=0.2.4
pkgrel=1
pkgdesc="FireMix - Firewire Mixer"
arch=('x86_64')
url="https://github.com/rusk911/firewire-mixer"
license=('GPL-3.0-only')
depends=(
  'webkit2gtk-4.1'
  'libayatana-appindicator'
  'alsa-lib'
  'openssl'
  'libhinawa'
  'libhitaki'
)
makedepends=(
  'git'
  'nodejs'
  'npm'
  'rust'
  'pkgconf'
  'librsvg'
  'xdotool'
)
options=('!debug')
source=(
  "${pkgname}-${pkgver}.tar.gz::https://github.com/rusk911/firewire-mixer/archive/refs/tags/v${pkgver}.tar.gz"
)
sha256sums=('SKIP')

build() {
  cd "$srcdir/firewire-mixer-${pkgver}"
  npm ci
  npm run tauri:build -- --no-bundle
}

package() {
  cd "$srcdir/firewire-mixer-${pkgver}"

  install -Dm755 \
    src-tauri/target/release/firemix \
    "$pkgdir/usr/bin/firemix"

  install -Dm644 \
    src-tauri/icons/icon.png \
    "$pkgdir/usr/share/icons/hicolor/128x128/apps/firemix.png"

  install -Dm644 \
    LICENSE \
    "$pkgdir/usr/share/licenses/${pkgname}/LICENSE"
}
