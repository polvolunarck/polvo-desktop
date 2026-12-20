#!/bin/sh
# Ambiente de build do Polvo Desktop neste host.
#
# Um restart do runtime apagou as dev libs apt (Fase 5) e depois o
# /tmp/pw-sysroot (Fase 6); o sysroot foi reconstruído em
# ./.sysroot (durável, fora do /tmp, ignorado pelo git) a partir
# dos .debs do cache do apt + libclang1-18/libllvm18 baixados do
# arquivo Ubuntu (só download + extração — NADA instalado no
# sistema). Uso:
#
#   . ./build-env.sh && cargo build --workspace
#
# Sem este env, o build falha no libspa-sys (bindgen precisa do
# libclang; pkg-config precisa dos .pc do PipeWire). Ver
# docs/STATUS.md "Erros conhecidos".

SYSROOT="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)/.sysroot"
if [ ! -d "$SYSROOT" ]; then
    echo "build-env.sh: sysroot não encontrado em $SYSROOT" >&2
    return 1 2>/dev/null || exit 1
fi
export PKG_CONFIG_PATH="$SYSROOT/usr/lib/x86_64-linux-gnu/pkgconfig"
export PKG_CONFIG_SYSROOT_DIR="$SYSROOT"
export LD_LIBRARY_PATH="$SYSROOT/usr/lib/x86_64-linux-gnu"
export LIBCLANG_PATH="$SYSROOT/usr/lib/x86_64-linux-gnu/libclang-18.so.1"
export BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/13/include -I/usr/include -I/usr/include/x86_64-linux-gnu"
