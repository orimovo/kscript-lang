#!/bin/sh
# Builds each allocator as one musl object. Usage: allocators.sh WORK
set -eu
work=$1; src=$(mktemp -d); cd "$src"
git -c advice.detachedHead=false clone -q --depth 1 --branch v3.7.3 https://github.com/microsoft/mimalloc.git
git -c advice.detachedHead=false clone -q --depth 1 --branch 5.4.0 https://github.com/jemalloc/jemalloc.git
# musl-gcc drops the system headers; the kernel's are needed for mimalloc.
mkdir kernel; for d in linux asm-generic; do ln -s /usr/include/$d kernel/$d; done
ln -s "/usr/include/$(uname -m)-linux-gnu/asm" kernel/asm
flags="-O3 -DNDEBUG -fPIC -ftls-model=initial-exec -idirafter kernel"
arm=; [ "$(uname -m)" = aarch64 ] && arm=-mno-outline-atomics
musl-gcc $arm $flags -DMI_MALLOC_OVERRIDE=1 -DMI_LIBC_MUSL=1 -Imimalloc/include -c mimalloc/src/static.c -o "$work/mimalloc.o" || echo "mimalloc failed"
(cd jemalloc && CC="musl-gcc $arm -idirafter $src/kernel" ./autogen.sh --disable-cxx --enable-static --disable-shared --disable-stats --disable-doc >configure.log 2>&1 && make -j4 build_lib_static >make.log 2>&1 && ld -r -o "$work/jemalloc.o" --whole-archive lib/libjemalloc.a) || { echo "jemalloc failed"; for f in jemalloc/*.log; do tail -n 15 "$f"; done; }
ls -l "$work"/*.o
