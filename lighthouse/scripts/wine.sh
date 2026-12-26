#!/bin/sh
# Runs a Windows program under Wine with a clean environment, for tests and pictures.
# WINEPREFIX and LIGHTHOUSE_* are passed on; each worktree should use its own WINEPREFIX.
P="${WINEPREFIX:-$HOME/.wine-lighthouse}"
D="${DISPLAY:-:77}"
[ -e "/tmp/.X11-unix/X${D#:}" ] || { Xvfb "$D" -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 1; }
exec env -i HOME="$HOME" PATH="$PATH" DISPLAY="$D" WINEPREFIX="$P" WINEDEBUG="${WINEDEBUG:--all}" WINEDLLOVERRIDES="mscoree,mshtml=" \
  LIGHTHOUSE_SOFT=1 LIGHTHOUSE_HOME="${LIGHTHOUSE_HOME:-}" LIGHTHOUSE_THEME="${LIGHTHOUSE_THEME:-dark}" LP_NUM_THREADS=2 wine "$@"
