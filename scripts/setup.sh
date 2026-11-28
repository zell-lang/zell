#!/bin/sh
# Development dependencies for building the Zell compiler (Ubuntu 24.04).
#
# Everything is LLVM 23, installed from apt.llvm.org: the compiler links it
# (llvm-sys 231: LLVM_SYS_231_PREFIX=/usr/lib/llvm-23), the runtime Makefile
# and the compiler use clang-23, scripts/bundle-targets.sh builds the
# compiler-rt builtins with it and scripts/build-lld.sh links bin/lld from
# liblld-23-dev.
set -e
apt-get update
apt-get install -y libzstd-dev zlib1g-dev libtinfo-dev \
    wget gnupg lsb-release software-properties-common
if ! command -v llvm-config-23 >/dev/null 2>&1; then
    wget -qO /tmp/llvm.sh https://apt.llvm.org/llvm.sh
    bash /tmp/llvm.sh 23
fi
apt-get install -y llvm-23-dev libpolly-23-dev clang-23 lld-23 liblld-23-dev
llvm-config-23 --version
