#!/usr/bin/env python3
"""Spore Finder (跨平台通用版) — 零第三方依賴 tkinter 小視窗，Windows / Linux / macOS 皆可直接執行。"""

import json
import os
import platform
import subprocess
import tkinter as tk
from tkinter import ttk
import urllib.parse
import urllib.request

API_BASE = "http://127.0.0.1:18090/api/search"


def fmt_size(b: int) -> str:
    if b < 1024:
        return f"{b} B"
    if b < 1024 * 1024:
        return f"{b / 1024:.1f} KB"
    return f"{b / (1024 * 1024):.2f} MB"


def open_native(path: str) -> None:
    system = platform.system()
    if system == "Windows":
        os.startfile(path)  # type: ignore[attr-defined]
    elif system == "Darwin":
        subprocess.Popen(["open", path], start_new_session=True)
    else:
        subprocess.Popen(["xdg-open", path], start_new_session=True)


class SporeFinderTk(tk.Tk):
    def __init__(self) -> None:
        super().__init__()
        self.title("Spore Finder — 離線 3 節點本機檔案搜尋 (Windows / Linux 通用)")
        self.geometry("880x660")
        self.cur_page = 1
        self.total_pages = 1
        self.current_items: list[dict] = []

        top = ttk.Frame(self, padding=10)
        top.pack(fill=tk.X)

        self.q_var = tk.StringVar()
        self.ext_var = tk.StringVar()

        q_entry = ttk.Entry(top, textvariable=self.q_var)
        q_entry.pack(side=tk.LEFT, fill=tk.X, expand=True, padx=(0, 8))
        q_entry.bind("<Return>", lambda *_: self.do_search(1))
        q_entry.focus_set()

        ttk.Label(top, text="副檔名/組合:").pack(side=tk.LEFT, padx=(0, 4))
        ext_entry = ttk.Entry(top, textvariable=self.ext_var, width=20)
        ext_entry.pack(side=tk.LEFT, padx=(0, 8))
        ext_entry.bind("<Return>", lambda *_: self.do_search(1))

        ttk.Button(top, text="搜尋", command=lambda: self.do_search(1)).pack(side=tk.LEFT)

        self.status_var = tk.StringVar(value="100% 離線 · 連線 127.0.0.1:18090 準備就緒")
        ttk.Label(self, textvariable=self.status_var, padding=(10, 0, 10, 6)).pack(fill=tk.X)

        # 結果表格（每頁 10 筆）
        mid = ttk.Frame(self, padding=(10, 0, 10, 6))
        mid.pack(fill=tk.BOTH, expand=True)

        cols = ("name", "ext", "size", "node", "path")
        self.tree = ttk.Treeview(mid, columns=cols, show="headings", height=12)
        self.tree.heading("name", text="檔名")
        self.tree.heading("ext", text="副檔名")
        self.tree.heading("size", text="大小")
        self.tree.heading("node", text="節點")
        self.tree.heading("path", text="完整路徑")
        self.tree.column("name", width=210)
        self.tree.column("ext", width=70, anchor=tk.CENTER)
        self.tree.column("size", width=80, anchor=tk.E)
        self.tree.column("node", width=100, anchor=tk.CENTER)
        self.tree.column("path", width=380)
        self.tree.pack(side=tk.LEFT, fill=tk.BOTH, expand=True)
        self.tree.bind("<Double-1>", lambda *_: self.open_selected(is_dir=False))

        sb = ttk.Scrollbar(mid, orient=tk.VERTICAL, command=self.tree.yview)
        sb.pack(side=tk.RIGHT, fill=tk.Y)
        self.tree.configure(yscrollcommand=sb.set)

        # 操作與分頁列
        bot = ttk.Frame(self, padding=10)
        bot.pack(fill=tk.X)

        ttk.Button(bot, text="開啟檔案", command=lambda: self.open_selected(False)).pack(side=tk.LEFT, padx=(0, 6))
        ttk.Button(bot, text="開所在資料夾", command=lambda: self.open_selected(True)).pack(side=tk.LEFT)

        self.next_btn = ttk.Button(bot, text="下一頁 →", command=lambda: self.do_search(self.cur_page + 1))
        self.next_btn.pack(side=tk.RIGHT)
        self.page_var = tk.StringVar(value="第 1 / 1 頁（每頁 10 筆）")
        ttk.Label(bot, textvariable=self.page_var, padding=(10, 0)).pack(side=tk.RIGHT)
        self.prev_btn = ttk.Button(bot, text="← 上一頁", command=lambda: self.do_search(self.cur_page - 1))
        self.prev_btn.pack(side=tk.RIGHT)

        self.after(150, lambda: self.do_search(1))

    def open_selected(self, is_dir: bool) -> None:
        sel = self.tree.selection()
        if not sel:
            return
        idx = int(sel[0])
        if 0 <= idx < len(self.current_items):
            target = self.current_items[idx]["dir"] if is_dir else self.current_items[idx]["path"]
            open_native(target)

    def do_search(self, page: int) -> None:
        self.cur_page = max(1, page)
        params = urllib.parse.urlencode({
            "q": self.q_var.get().strip(),
            "ext": self.ext_var.get().strip(),
            "page": self.cur_page,
            "per_page": 10,
        })
        try:
            with urllib.request.urlopen(f"{API_BASE}?{params}", timeout=3) as resp:
                data = json.loads(resp.read().decode("utf-8"))
        except Exception as e:
            self.status_var.set(f"無法連上 127.0.0.1:18090（請先啟動 spore-swarm）：{e}")
            return

        self.cur_page = data["page"]
        self.total_pages = data["total_pages"]
        self.current_items = data["items"]

        for row in self.tree.get_children():
            self.tree.delete(row)

        for idx, it in enumerate(self.current_items):
            self.tree.insert(
                "",
                tk.END,
                iid=str(idx),
                values=(it["name"], it["ext"] or "-", fmt_size(it["size"]), it["node"], it["path"]),
            )

        self.status_var.set(
            f"共命中 {data['total']} / {data['indexed']} 個檔案 · 3 節點長連線 {data['swarm_us']/1000:.2f} ms（雙擊列表直接開啟）"
        )
        self.page_var.set(f"第 {self.cur_page} / {self.total_pages} 頁（每頁 10 筆）")
        self.prev_btn.configure(state=tk.NORMAL if self.cur_page > 1 else tk.DISABLED)
        self.next_btn.configure(state=tk.NORMAL if self.cur_page < self.total_pages else tk.DISABLED)


if __name__ == "__main__":
    SporeFinderTk().mainloop()
