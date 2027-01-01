#!/bin/bash
cd "$(dirname "$0")"
if command -v python3 >/dev/null 2>&1; then
  exec python3 web_app.py --auto-exit
else
  echo "请先安装 Python 3.9+（https://www.python.org/downloads/）后再双击运行。"
  read -p "按回车键退出..."
fi
