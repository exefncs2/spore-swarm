# Changelog

## [v1.0.2] - 2026-12-03

### Added
- 新增 **Windows / Linux / macOS 跨平台通用小視窗（`spore-finder-tk.py`）**：採用 Python 內建 `tkinter`，免安裝第三方介面套件，Windows 自動以 `os.startfile` 開啟檔案與檔案總管。
- 預設掃描路徑改為跨平台自動偵測 `HOME` / `USERPROFILE`（亦支援透過命令列參數指定任意目錄）。

## [v1.0.1] - 2026-12-03

### Documentation
- 改寫 `README.md`：新增給一般讀者的白話說明與生活比喻，並以直白方式記錄「探索對外搜尋引擎後，因底層仍須仰賴大廠伺服器而果斷轉向 100% 離線本機搜尋」的決策過程。

## [v1.0.0] - 2026-12-03

### Added
- **純 Rust 零依賴多節點分片 Router（`src/main.rs`）**：支援 3 顆 `SporeFlow` 容器長連線連線池（Persistent Binary Pipe）、Scatter-Gather 並行廣播、單節點斷線自動容錯與查詢緩衝區 `0x00` 實體歸零。
- **100% 離線本機檔案與內容索引**：遞迴掃描本機指定目錄，支援任意副檔名與檔名組合過濾，並平均分片灌入多節點唯讀記憶體池。
- **原生 GTK4 桌面搜尋小視窗（`spore-finder.py`）**：提供關鍵字＋副檔名組合輸入、每頁 10 筆分頁切換、即時顯示 3 節點耗時與 `0x00` 歸零時間，並支援一鍵開啟檔案或所在資料夾。
- **容器化建置與部署檔**：新增 `Containerfile` 與 3 節點 `compose.yaml`，所有埠嚴格綁定 `127.0.0.1`。

### Architecture Decision
- 初期曾探索串接對外搜尋引擎（Wikipedia API / 本機 `SearXNG` 與瀏覽器擴充套件），但實測確認對外全網搜尋終究無法擺脫大廠索引伺服器；遂於 `v1.0.0` 移除所有外部搜尋依賴，專注於 100% 離線自主的多節點本機檔案與內容極速搜尋。
