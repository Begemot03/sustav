#!/usr/bin/env bash
# Кросс-сборка sustav.exe из Linux/WSL.
# Нужен llvm-mingw (https://github.com/mstorsjo/llvm-mingw/releases, архив *-ucrt-ubuntu-*-x86_64.tar.xz).
# Укажите путь к распакованной папке: LLVM_MINGW=~/toolchains/llvm-mingw-... ./build-windows.sh
set -euo pipefail
cd "$(dirname "$0")"

: "${LLVM_MINGW:=$(ls -d "$HOME"/toolchains/llvm-mingw-* 2>/dev/null | head -1)}"
if [ -z "${LLVM_MINGW}" ] || [ ! -x "${LLVM_MINGW}/bin/x86_64-w64-mingw32-clang" ]; then
    echo "Не найден llvm-mingw. Задайте переменную LLVM_MINGW." >&2
    exit 1
fi

rustup target add x86_64-pc-windows-gnullvm >/dev/null
export PATH="${LLVM_MINGW}/bin:${PATH}"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
# crt-static: libunwind вшивается в exe — никаких libunwind.dll рядом не нужно.
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS="-C target-feature=+crt-static"
cargo build --release --target x86_64-pc-windows-gnullvm

mkdir -p dist
rm -f dist/spine-animator.exe  # прежнее имя
cp target/x86_64-pc-windows-gnullvm/release/sustav.exe dist/
rm -f dist/libunwind.dll
# Проверка: exe не должен зависеть от DLL из llvm-mingw (только системные Windows).
if llvm-objdump -p dist/sustav.exe | grep -i "DLL Name" | grep -qiE "unwind|c\+\+|libgcc|winpthread"; then
    echo "Внимание: exe зависит от несистемных DLL:" >&2
    llvm-objdump -p dist/sustav.exe | grep -i "DLL Name" >&2
    exit 1
fi
cp -r demo dist/
echo "Готово: dist/sustav.exe"
