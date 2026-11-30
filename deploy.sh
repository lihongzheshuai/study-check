#!/usr/bin/env bash
set -euo pipefail

APP_DIR="/home/ubuntu/study-check-app"
BACKUP_DIR="/home/ubuntu/study-check-app/backups"
mkdir -p "$BACKUP_DIR"

if [ -f "$APP_DIR/data/study_check.db" ]; then
  TS=$(date +"%Y%m%d_%H%M%S")
  python3 -c "import sqlite3; src=sqlite3.connect('$APP_DIR/data/study_check.db'); dst=sqlite3.connect('$BACKUP_DIR/study_check_$TS.db'); src.backup(dst); dst.close(); src.close()"
  ls -1t "$BACKUP_DIR"/study_check_*.db 2>/dev/null | tail -n +15 | xargs -r rm -f
  echo "[Backup] Database backed up to $BACKUP_DIR/study_check_$TS.db"
fi

sudo systemctl restart study-check.service
sleep 1
systemctl is-active study-check.service
echo "[Deploy] study-check.service is active on 127.0.0.1:8690"
