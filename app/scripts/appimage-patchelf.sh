#!/bin/sh
# linuxdeploy sets a library path in every program of the AppImage. The pinned herdr is statically linked: it needs
# none, and patchelf leaves the x86_64 one crashing at startup. Keep it as it is and pass on every other file.
set -eu
for file; do :; done
case "$file" in
  */runtime/herdr) exit 0 ;;
esac
exec patchelf "$@"
