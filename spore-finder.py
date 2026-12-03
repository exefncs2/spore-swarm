#!/usr/bin/env python3
"""Spore Finder — 原生 GTK4 本機檔案與內容極速搜尋小視窗（直連 127.0.0.1:18090 3 節點大孢群）"""

import json
import subprocess
import urllib.parse
import urllib.request
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, Gio, GLib

API_BASE = "http://127.0.0.1:18090/api/search"


def fmt_size(b: int) -> str:
    if b < 1024:
        return f"{b} B"
    if b < 1024 * 1024:
        return f"{b / 1024:.1f} KB"
    return f"{b / (1024 * 1024):.2f} MB"


class SporeFinderWindow(Gtk.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title="🍄 Spore Finder — 離線 3 節點本機檔案搜尋")
        self.set_default_size(860, 680)
        self.cur_page = 1
        self.total_pages = 1

        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        root.set_margin_top(12)
        root.set_margin_bottom(12)
        root.set_margin_start(14)
        root.set_margin_end(14)
        self.set_child(root)

        # 搜尋列：關鍵字 + 副檔名/檔名組合 + 搜尋按鈕
        bar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.q_entry = Gtk.Entry()
        self.q_entry.set_placeholder_text("搜尋檔名或檔案內文（留空可純篩副檔名）...")
        self.q_entry.set_hexpand(True)
        self.q_entry.connect("activate", lambda *_: self.do_search(1))

        self.ext_entry = Gtk.Entry()
        self.ext_entry.set_placeholder_text("副檔名/組合 (例: .rs,.md 或 *.py)")
        self.ext_entry.set_width_chars(24)
        self.ext_entry.connect("activate", lambda *_: self.do_search(1))

        btn = Gtk.Button(label="搜尋")
        btn.add_css_class("suggested-action")
        btn.connect("clicked", lambda *_: self.do_search(1))

        bar.append(self.q_entry)
        bar.append(self.ext_entry)
        bar.append(btn)
        root.append(bar)

        # 狀態列（3 節點耗時與 0x00 歸零狀態）
        self.status_lbl = Gtk.Label(label="🔒 100% 離線 · 零外網請求 · 準備就緒")
        self.status_lbl.set_xalign(0)
        self.status_lbl.set_wrap(True)
        root.append(self.status_lbl)

        # 結果清單（可捲動）
        scroll = Gtk.ScrolledWindow()
        scroll.set_vexpand(True)
        self.list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        scroll.set_child(self.list_box)
        root.append(scroll)

        # 分頁列（每頁 10 筆）
        pager = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        pager.set_halign(Gtk.Align.CENTER)
        self.prev_btn = Gtk.Button(label="← 上一頁")
        self.prev_btn.connect("clicked", lambda *_: self.do_search(self.cur_page - 1))
        self.page_lbl = Gtk.Label(label="第 1 / 1 頁（每頁 10 筆）")
        self.next_btn = Gtk.Button(label="下一頁 →")
        self.next_btn.connect("clicked", lambda *_: self.do_search(self.cur_page + 1))
        pager.append(self.prev_btn)
        pager.append(self.page_lbl)
        pager.append(self.next_btn)
        root.append(pager)

        # 啟動即顯示第一頁
        GLib.idle_add(lambda: self.do_search(1) or False)

    def clear_list(self):
        child = self.list_box.get_first_child()
        while child is not None:
            nxt = child.get_next_sibling()
            self.list_box.remove(child)
            child = nxt

    def open_path(self, path: str):
        subprocess.Popen(["xdg-open", path], start_new_session=True)

    def do_search(self, page: int):
        q = self.q_entry.get_text().strip()
        ext = self.ext_entry.get_text().strip()
        self.cur_page = max(1, page)
        params = urllib.parse.urlencode({
            "q": q,
            "ext": ext,
            "page": self.cur_page,
            "per_page": 10,
        })
        try:
            with urllib.request.urlopen(f"{API_BASE}?{params}", timeout=3) as resp:
                data = json.loads(resp.read().decode("utf-8"))
        except Exception as e:
            self.status_lbl.set_text(f"❌ 無法連上本機 3 節點引擎 (127.0.0.1:18090): {e}")
            return

        self.cur_page = data["page"]
        self.total_pages = data["total_pages"]
        nodes_txt = " | ".join(
            f"{n['name']}: {n['compute_us']:.0f}µs (0x00:{n['zero_us']:.0f}µs)"
            if n["ok"] else f"{n['name']}: 離線"
            for n in data["nodes"]
        )
        self.status_lbl.set_text(
            f"共命中 {data['total']} / {data['indexed']} 個檔案 · 3 節點長連線 {data['swarm_us']/1000:.2f} ms · {nodes_txt}"
        )

        self.clear_list()
        items = data["items"]
        if not items:
            empty = Gtk.Label(label="查無符合條件的本機檔案")
            empty.set_margin_top(24)
            self.list_box.append(empty)
        else:
            for idx, it in enumerate(items):
                card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
                card.set_margin_top(4)
                card.set_margin_bottom(4)
                card.set_margin_start(6)
                card.set_margin_end(6)

                row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
                num = (self.cur_page - 1) * 10 + idx + 1
                title = Gtk.Label()
                title.set_markup(
                    f"<b>{num}. {GLib.markup_escape_text(it['name'])}</b>  "
                    f"<span size='small' alpha='70%'>[{GLib.markup_escape_text(it['ext'] or '無副檔名')} · {fmt_size(it['size'])} · {it['node']}]</span>"
                )
                title.set_xalign(0)
                title.set_hexpand(True)

                open_btn = Gtk.Button(label="開啟檔案")
                open_btn.connect("clicked", lambda _b, p=it["path"]: self.open_path(p))
                dir_btn = Gtk.Button(label="開資料夾")
                dir_btn.connect("clicked", lambda _b, d=it["dir"]: self.open_path(d))

                row.append(title)
                row.append(open_btn)
                row.append(dir_btn)
                card.append(row)

                path_lbl = Gtk.Label(label=it["path"])
                path_lbl.set_xalign(0)
                path_lbl.set_selectable(True)
                path_lbl.set_ellipsize(3)
                card.append(path_lbl)

                if it["snippet"]:
                    snip = Gtk.Label(label=it["snippet"][:160])
                    snip.set_xalign(0)
                    snip.set_wrap(True)
                    card.append(snip)

                sep = Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL)
                card.append(sep)
                self.list_box.append(card)

        self.page_lbl.set_text(f"第 {self.cur_page} / {self.total_pages} 頁（每頁 10 筆）")
        self.prev_btn.set_sensitive(self.cur_page > 1)
        self.next_btn.set_sensitive(self.cur_page < self.total_pages)


class SporeFinderApp(Gtk.Application):
    def __init__(self):
        super().__init__(application_id="dev.spore.finder", flags=Gio.ApplicationFlags.FLAGS_NONE)

    def do_activate(self):
        win = self.props.active_window
        if not win:
            win = SporeFinderWindow(self)
        win.present()


if __name__ == "__main__":
    app = SporeFinderApp()
    app.run(None)
