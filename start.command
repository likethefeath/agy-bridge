#!/bin/sh
cd "$(dirname "$0")" || exit 1
if ! command -v node >/dev/null 2>&1; then
  echo "Node.js belum terinstall. Install dulu dari https://nodejs.org lalu klik file ini lagi."
  read -r _
  exit 1
fi
echo "AGY Bridge berjalan. Browser akan terbuka ke http://127.0.0.1:50999/"
echo "Jangan tutup jendela ini selama bridge dipakai."
(sleep 1; open http://127.0.0.1:50999/ 2>/dev/null || xdg-open http://127.0.0.1:50999/ 2>/dev/null) &
node src/server.js
