#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
export DOCKER_BUILDKIT=1

TARGET="${1:-all}"
OUT_DIR="${2:-out}"

case "$TARGET" in
  check)
    docker build --target check .
    exit 0
    ;;
  linux)   STAGE="export-linux" ;;
  windows) STAGE="export-windows" ;;
  ha)      STAGE="export-ha" ;;
  all)     STAGE="export-all" ;;
  *)
    echo "Usage: $0 [all|linux|windows|ha|check] [out_dir]" >&2
    exit 1
    ;;
esac

mkdir -p "$OUT_DIR"
docker build --target "$STAGE" --output "type=local,dest=$OUT_DIR" .
ls -lh "$OUT_DIR"
