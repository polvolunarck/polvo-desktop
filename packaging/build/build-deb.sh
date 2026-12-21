#!/bin/sh
# build-deb.sh — monta polvo-desktop_0.1.0-1_amd64.deb com dpkg-deb.
#
# Uso (a partir da raiz do repo):
#   . ./build-env.sh && cargo build --release --locked
#   sh packaging/build/build-deb.sh
#
# Saída: packaging/build/polvo-desktop_0.1.0-1_amd64.deb
# (a árvore de staging é apagada ao final; só o .deb fica).
#
# Por que dpkg-deb e não debuild: falta o toolchain debhelper/cargo
# neste host e a tarefa proíbe instalar (ver ADR 0016, seção 7).
# O debian/rules fica pronto para o build futuro com debhelper.
#
# Lição do Polvo OS (build #75): o `chmod 755` explícito abaixo é
# obrigatório — nenhum transporte preserva +x por garantia.

set -e

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
STAGE="$ROOT/packaging/build/staging"
DEB="$ROOT/packaging/build/polvo-desktop_0.1.0-1_amd64.deb"
CONTROL_SRC="$ROOT/packaging/debian/control"

for b in polvo-shell polvo-settings polvo-runner polvo-compositor; do
    if [ ! -x "$ROOT/target/release/$b" ]; then
        echo "build-deb.sh: binário release ausente: target/release/$b" >&2
        echo "rode antes: . ./build-env.sh && cargo build --release --locked" >&2
        exit 1
    fi
done

rm -rf "$STAGE" "$DEB"
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" \
    "$STAGE/etc/pam.d" \
    "$STAGE/usr/share/polvo-desktop" \
    "$STAGE/usr/share/wayland-sessions" \
    "$STAGE/usr/lib/udev/rules.d" \
    "$STAGE/usr/share/doc/polvo-desktop"

# Binários (755 explícito — lição do build #75).
install -m 755 "$ROOT/target/release/polvo-shell" "$STAGE/usr/bin/polvo-shell"
install -m 755 "$ROOT/target/release/polvo-settings" "$STAGE/usr/bin/polvo-settings"
install -m 755 "$ROOT/target/release/polvo-runner" "$STAGE/usr/bin/polvo-runner"
install -m 755 "$ROOT/target/release/polvo-compositor" "$STAGE/usr/bin/polvo-compositor"
install -m 755 "$ROOT/packaging/session/polvo-desktop-session" "$STAGE/usr/bin/polvo-desktop-session"
install -m 755 "$ROOT/packaging/session/polvo-compositor-session" "$STAGE/usr/bin/polvo-compositor-session"

# Sessão, config do Niri e exemplo de config (644).
install -m 644 "$ROOT/packaging/session/niri-polvo.kdl" "$STAGE/usr/share/polvo-desktop/niri-polvo.kdl"
install -m 644 "$ROOT/packaging/session/foot.ini" "$STAGE/usr/share/polvo-desktop/foot.ini"
install -m 644 "$ROOT/packaging/config-example/config.toml.example" "$STAGE/usr/share/polvo-desktop/config.toml.example"
install -m 644 "$ROOT/packaging/session/polvo.desktop" "$STAGE/usr/share/wayland-sessions/polvo.desktop"
install -m 644 "$ROOT/packaging/session/polvo-compositor.desktop" "$STAGE/usr/share/wayland-sessions/polvo-compositor.desktop"

# Serviço PAM da tela de bloqueio (ADR 0052) — sem ele o
# compositor cai para o serviço "login".
install -m 644 "$ROOT/packaging/pam.d/polvo-compositor" "$STAGE/etc/pam.d/polvo-compositor"

# Regra udev do VT da sessão (ADR 0055): sem ela o compositor
# não abre /dev/ttyN na sessão do LightDM e não repõe KD_TEXT.
install -m 644 "$ROOT/packaging/udev/70-polvo-vt.rules" "$STAGE/usr/lib/udev/rules.d/70-polvo-vt.rules"

# Docs do pacote (644) + licenças das fontes embutidas (OFL).
install -m 644 "$ROOT/assets/fonts/LICENSE-OFL.txt" "$STAGE/usr/share/doc/polvo-desktop/LICENSE-OFL.txt"
install -m 644 "$ROOT/crates/polvo-text/assets/LICENSE-Inter.txt" "$STAGE/usr/share/doc/polvo-desktop/LICENSE-Inter.txt"
install -m 644 "$ROOT/packaging/debian/changelog" "$STAGE/usr/share/doc/polvo-desktop/changelog.Debian"
install -m 644 "$ROOT/packaging/debian/copyright" "$STAGE/usr/share/doc/polvo-desktop/copyright"
install -m 644 "$ROOT/packaging/README.md" "$STAGE/usr/share/doc/polvo-desktop/README.packaging.md"

# DEBIAN/control (binário): campos fixos + Depends/Recommends/
# Suggests/Description extraídos do debian/control (fonte única).
# Installed-Size: soma dos arquivos instalados (KiB), como o
# dpkg-buildpackage geraria — calculado DEPOIS das cópias.
INSTALLED_SIZE=$(du -s --apparent-size -k "$STAGE" | cut -f1)
{
    echo "Package: polvo-desktop"
    echo "Version: 0.1.0-1"
    echo "Section: x11"
    echo "Priority: optional"
    echo "Architecture: amd64"
    echo "Maintainer: Polvo Desktop contributors"
    echo "Installed-Size: $INSTALLED_SIZE"
    grep '^Depends:' "$CONTROL_SRC"
    grep '^Recommends:' "$CONTROL_SRC"
    grep '^Suggests:' "$CONTROL_SRC"
    sed -n '/^Description:/,$p' "$CONTROL_SRC"
} > "$STAGE/DEBIAN/control"

# O staging herda as permissões do diretório-pai (setgid 2770 no
# repo); o dpkg-deb exige DEBIAN com permissão entre 0755 e 0775.
find "$STAGE" -type d -exec chmod 755 {} +
chmod 644 "$STAGE/DEBIAN/control"
# postinst: setcap cap_sys_tty_config no compositor (ADR 0055).
install -m 755 "$ROOT/packaging/debian/postinst" "$STAGE/DEBIAN/postinst"

dpkg-deb --build "$STAGE" "$DEB"
rm -rf "$STAGE"
echo "build-deb.sh: $DEB"
ls -l "$DEB"
