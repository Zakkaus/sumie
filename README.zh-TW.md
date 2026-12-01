<img src="assets/icons/hicolor/scalable/apps/sumie.svg" alt="" width="96">

# sumie

[English](README.md)

sumie 是適用於 Linux Wayland 與 macOS 的 GPU 終端機模擬器，以 Rust 編寫。終端機模擬採用 libghostty-vt，繪製採用 wgpu：Linux 使用 Vulkan 或 OpenGL ES，macOS 使用 Metal。

sumie 目前為預覽版，功能仍有未完善之處，各版本之間的行為也可能改變。

## 下載

0.1.3 版：

| 平台 | 檔案 |
| --- | --- |
| Linux x86_64 | [sumie-0.1.3-x86_64-linux.tar.gz](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/sumie-0.1.3-x86_64-linux.tar.gz) |
| Linux aarch64 | [sumie-0.1.3-aarch64-linux.tar.gz](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/sumie-0.1.3-aarch64-linux.tar.gz) |
| macOS（Apple 晶片） | [sumie-0.1.3-aarch64-macos.dmg](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/sumie-0.1.3-aarch64-macos.dmg) |

下載後請以 [`SHA256SUMS`](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/SHA256SUMS) 核對。其他版本見[發行頁面](https://github.com/Zakkaus/sumie/releases)。安裝步驟與 macOS Gatekeeper 警告的處理方式見[安裝](#安裝)。

![macOS 上的 sumie：標題列與終端機背景同色，在 Starship 提示字元下執行 fastfetch](docs/images/screenshot.png)

## 功能

- 在 Linux Wayland 與 Apple 晶片的 macOS 上執行登入 shell。
- 有編號的分頁與分割窗格，可依方向切換窗格，也可讓窗格填滿分頁；Linux 版還能以鍵盤調整窗格大小。
- 平順捲動的捲動記錄，搜尋可跨越自動換行。
- 文字選取、剪貼簿快捷鍵與可點選的連結；Wayland 合成器支援時，也可使用 primary selection。
- 兩個平台的輸入法都可在游標處組字。Wayland 合成器支援時，可使用非整數比例縮放。
- Kitty 圖形協定，支援直接傳輸與本機共用記憶體傳輸、動畫圖片及可調整的縮圖。
- bash、zsh 與 fish 的 shell 整合；新分頁與新窗格沿用目前窗格的工作目錄。
- Wayland 上的桌面通知，以及兩個平台上的 OSC 9;4 進度顯示。
- 即時重新載入的 TOML 設定檔、設定編輯器，以及匯入 Ghostty 的字型、配色與快捷鍵。
- 介面語言：英文、繁體中文、簡體中文與日文。
- 可調整背景不透明度與模糊，支援 macOS 與提供模糊效果的 Wayland 合成器。

## 安裝

從[發行頁面](https://github.com/Zakkaus/sumie/releases)下載封存檔，並以 `SHA256SUMS` 核對。

**Linux。** `sumie-VERSION-x86_64-linux.tar.gz` 與 `sumie-VERSION-aarch64-linux.tar.gz` 內含執行檔、terminfo 原始碼、shell 整合指令稿、桌面項目與圖示。解壓縮後可在該目錄執行 `./sumie`。執行檔需要 Wayland 合成器，沒有 X11 後端。

若要在應用程式選單啟動 sumie，請於解壓縮後的目錄執行：

```sh
install -Dm755 sumie "$HOME/.local/bin/sumie"
mkdir -p "${XDG_DATA_HOME:-$HOME/.local/share}"
cp -R share/. "${XDG_DATA_HOME:-$HOME/.local/share}/"
```

請確認桌面工作階段的 `PATH` 包含 `~/.local/bin`。

Linux 版需要 `libwayland-client.so.0`、`libxkbcommon.so.0` 與 `libfontconfig.so.1`。預設使用 Vulkan，需要 `libvulkan.so.1` 與 Vulkan 驅動程式；找不到 Vulkan 介面卡時改用 OpenGL ES 3，需要 `libEGL.so.1`、`libwayland-egl.so.1` 與驅動程式。設定 `SUMIE_GPU_BACKEND=gl` 可直接使用 OpenGL ES 3。若要使用 `xterm-sumie`，請安裝 ncurses 提供的 `tic`。

**macOS。** `sumie-VERSION-aarch64-macos.dmg` 僅適用於 Apple 晶片。開啟後將 `sumie.app` 拖曳到「應用程式」。此 App 使用臨時簽章（ad-hoc），並非 Developer ID 簽章，也未經公證，因此下載後會被 macOS 隔離。請擇一處理：

- 先開啟 App 一次並關閉警告，再到「系統設定」的「隱私權與安全性」，按一下**強制打開**。
- 或移除隔離屬性：`xattr -dr com.apple.quarantine /Applications/sumie.app`。

僅在 macOS 26 與 27 上測試。部署目標為 macOS 13.0。

## 使用

| 操作 | Linux | macOS |
| --- | --- | --- |
| 複製、貼上 | Ctrl+Shift+C、Ctrl+Shift+V | Cmd+C、Cmd+V |
| 新增分頁 | Ctrl+Shift+T | Cmd+T |
| 新增視窗 | Ctrl+Shift+N | Cmd+N |
| 向右、向下分割窗格 | Ctrl+Shift+E、Ctrl+Shift+O | Cmd+E、Cmd+O |
| 切換到相鄰窗格 | Ctrl+Shift+方向鍵 | Cmd+方向鍵 |
| 關閉目前窗格 | Ctrl+Shift+W | Cmd+W |
| 搜尋 | Ctrl+Shift+F | Cmd+F |
| 開啟設定 | Ctrl+, | Cmd+, |

選取、連結、搜尋、分頁與窗格、字型大小、輸入法、shell 整合、捲動、滑鼠追蹤與圖片的說明見 [docs/usage.zh-TW.md](docs/usage.zh-TW.md)。

## 建置與檢查

建置需要 Rust 1.96 以上版本與 Zig 0.17。請將 Zig 加入 `PATH`，或以 `ZIG` 指定執行檔。首次建置需要 `curl`、`tar` 與 `shasum` 下載、驗證和解開 Ghostty 原始碼。
Linux 另需 `pkg-config` 與 Wayland、xkbcommon 的開發檔案（Debian 和 Ubuntu 為 `libwayland-dev` 與 `libxkbcommon-dev`）。macOS 另需 Xcode 命令列工具。

備妥所需工具後，在儲存庫根目錄執行 `cargo build --workspace --locked`。

安裝 Git、Python 3.11 以上版本、rustfmt 與 Clippy 後，在儲存庫根目錄執行 `scripts/check-all.sh`。加上 `--fast` 可略過會暫時修改原始碼的反向驗證。crate 邊界與 Git hook 安裝方式見 [ARCHITECTURE.md](ARCHITECTURE.md)。

## 設定 sumie

建立 `$XDG_CONFIG_HOME/sumie/sumie.toml`；未設定 `XDG_CONFIG_HOME` 時，使用 `~/.config/sumie/sumie.toml`。

```toml
#:schema ./sumie.schema.json
include = []
minimum-contrast = 1.1 # 設為 1.0 可停用文字對比校正
scrollback-limit = 50000000

[window]
padding-x = 4
padding-y = 6
padding-color = "background"

[font]
family = "JetBrains Mono"
size = 15.0
hinting = "light"

[colors]
foreground = "#ffffff"
background = "#122738"

[cursor]
style = "block"
blink = true
```

在 Linux 與 macOS 上，儲存主設定檔或 `include` 引入的檔案即可套用變更，不必重新啟動 sumie。設定有誤時，sumie 會沿用上一份有效設定，並在視窗頂端顯示檔名、行號與欄號，直到儲存有效的設定為止。
若有設定 `font.family`，字型載入失敗時，視窗頂端會顯示該設定的檔名與行號。
若設定檔的符號連結指向尚不存在的檔案，在目標路徑儲存檔案也會觸發重新載入。

sumie 預設使用系統的 `monospace` 字型及 Windows Terminal 的 Campbell 配色。若要使用範例中的 JetBrains Mono，請先自行安裝。範例也指定了 Cobalt2 的文字色與背景色。如需更改 ANSI 配色，請在 `colors.palette` 中依索引順序列出全部 16 個色碼，格式為 `#rrggbb`。

`scrollback-limit` 以位元組設定捲動記錄的近似上限。調低上限可能立即刪除較舊的記錄。設為 `0` 會清除並停用捲動記錄。

| `[window]` 設定 | 預設值 | 說明 |
| --- | ---: | --- |
| `padding-x` | `4` | 各窗格左右兩側的內距，以邏輯畫素為單位。 |
| `padding-y` | `6` | 各窗格上下兩側的內距，以邏輯畫素為單位。 |
| `padding-color` | `"background"` | `"background"` 以預設背景色填滿內距。`"extend"` 將最外側字元格的背景色延伸到內距，與 Ghostty 的 `window-padding-color = extend` 相同；含預設背景字元格或 Powerline 符號的列仍使用預設背景色。兩種模式都會將整格以外剩餘的畫素平均分配到格線兩側。 |
| `background-opacity` | `0.9` | 預設背景、窗格內距與窗格間隙的不透明度，範圍從 `0.0`（完全透明）到 `1.0`（完全不透明）。文字、分頁列及程式指定的背景色不受影響。在 macOS 上，低於 `1.0` 時視窗本身也會變成半透明，透出後方的桌面。 |
| `background-blur` | `true` | 模糊半透明視窗後方的內容。Linux 需要 Wayland 合成器透過 `ext-background-effect-v1` 提供模糊效果，不支援時背景仍為半透明，但不會模糊。macOS 與其他終端機一樣使用視窗伺服器的私有介面。 |
| `confirm-close` | `true` | 關閉視窗、分頁或窗格時，若仍有前景程式在執行，先要求確認。 |

按 `y` 確認關閉，按 Enter 取消。macOS 的 Cmd+Q 和結束選單也會詢問；登出或關機時不詢問。

未啟用括號式貼上時，將含換行的文字貼到終端機會先要求確認，因為文字可能會以指令執行。按 Enter 或 `y` 確認貼上。Esc 和 `n` 可取消兩種確認。

輸入佇列放不下整筆貼上時，sumie 會顯示目前介面語言的提示，不顯示剪貼簿內容，也不會將任何貼上內容交給終端機內的程式。

將 `padding-x` 或 `padding-y` 設為 `0` 可取消該方向的內距。

粗體和斜體優先使用同一字型家族的對應樣式，不改變字元格大小。SGR 2 將前景的不透明度降至 50%。底線支援單線、雙線、波浪線、點線和虛線，可用 SGR 58 單獨指定顏色。刪除線、頂線和底線可同時顯示。

`cursor.style` 可設為 `block`、`bar` 或 `underline`。終端機內的程式可用 DECSCUSR 覆寫形狀與閃爍設定，直到重設為止。視窗失焦時，可見的游標改為不閃爍的空心方框。

將 `language` 設為 `en`（英文）、`zh-TW`（繁體中文）、`zh-CN`（簡體中文）或 `ja`（日文）可選擇介面語言。預設值 `auto` 依序讀取 `LC_ALL`、`LC_MESSAGES`、`LANG`，採用第一個非空值；無法辨識時使用英文。中文語系標籤中的 `Hans` 或 `Hant` 優先於地區，例如 `zh-Hans-TW` 選用簡體中文。

在終端機執行 `sumie config` 可編輯設定。在 sumie 按 Ctrl+,（Linux）或 Cmd+,（macOS）可在新分頁開啟設定。按 Tab 或 1–5 切換分類，按 ↑／↓ 選取項目。點一下選取，再點一下修改。

在快捷鍵項目按 Enter 即可錄製，與其他動作衝突時會顯示該動作的名稱，不會覆寫。將 `settings-vim-keys` 設為 `false` 可停用 `h`、`j`、`k`、`l`。

衝突檢查也涵蓋仍生效的預設替代按鍵。在 Linux 上，錄製與 Ghostty 匯入都不接受含 Super 的快捷鍵。

按 ←／→ 或 Enter 修改其他項目，按 `/` 搜尋。按 `r` 移除目前生效的設定值，改用優先順序較低的引入檔設定或內建預設值。變更會立即儲存。按 Esc 或 `q` 離開。

若另一個 sumie 正在儲存，請等儲存完成再試。若設定檔的符號連結已指向別處，請重新開啟編輯項目再儲存。

執行 `sumie config import ghostty [PATH]` 可匯入 Ghostty 的字型、配色、內距顏色與快捷鍵。未指定路徑時，Linux 會在 `$XDG_CONFIG_HOME/ghostty`（預設為 `~/.config/ghostty`）依序尋找 `config.ghostty`、`config`，並讀取先找到的檔案。macOS 則先讀 `config` 再讀 `config.ghostty`，依此順序讀取 XDG 目錄，再讀 `~/Library/Application Support/com.mitchellh.ghostty`。指定路徑時只讀取該檔案。

sumie 只會寫入尚未設定的項目，遇到衝突的快捷鍵會略過，並列出所有略過的行。重複的單值設定、同一索引的色碼或同一按鍵組合的設定，都取最後一筆。`font-family` 則取最後一次清空後指定的第一個字型。`theme` 最先讀取，所以設定檔會蓋過它；絕對路徑直接讀取，名稱則先找 `$XDG_CONFIG_HOME/ghostty/themes`，再找 Ghostty 安裝的主題（macOS 為 `/Applications/Ghostty.app/Contents/Resources/ghostty/themes`，Linux 為 `/usr/share/ghostty/themes`）。找不到的主題和 `light:…,dark:…` 的組合會略過。不讀取引入檔和連續按鍵的快捷鍵。

`size` 以點數為單位：macOS 上一點等於一個邏輯畫素，與 Terminal.app 和 Ghostty 相同；Linux 上以 96 DPI 換算。執行 `sumie config show --defaults` 可檢視所有選項與預設值。
要啟用編輯器自動補全，請在設定目錄執行 `sumie config schema > sumie.schema.json`。
比對字型時，`SUMIE_FONT`、`SUMIE_FONT_PX`（邏輯畫素）、`SUMIE_FONT_WEIGHT` 和 `SUMIE_FONT_HINTING` 優先於設定檔。

## 授權

[GNU Affero 通用公眾授權條款第 3 版或更新版本](LICENSE)（`AGPL-3.0-or-later`）。
