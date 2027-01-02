import fs from 'node:fs';

const { version } = JSON.parse(fs.readFileSync('package.json', 'utf8'));

// 1. src-tauri/Cargo.toml
let cargo = fs.readFileSync('src-tauri/Cargo.toml', 'utf8');
cargo = cargo.replace(
  /(\[package\][\s\S]*?\nversion\s*=\s*")[^"]+(")/,
  `$1${version}$2`
);
fs.writeFileSync('src-tauri/Cargo.toml', cargo);

// 2. PKGBUILD
let pkgbuild = fs.readFileSync('PKGBUILD', 'utf8');
pkgbuild = pkgbuild
  .replace(/^pkgver=.*/m, `pkgver=${version}`)
  .replace(/^pkgrel=.*/m, 'pkgrel=1');
fs.writeFileSync('PKGBUILD', pkgbuild);
