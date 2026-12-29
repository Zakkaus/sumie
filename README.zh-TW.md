<img src="assets/icons/hicolor/scalable/apps/sumie.svg" alt="" width="96">

# sumie

[English](README.md)

sumie 是適用於 Linux Wayland 與 macOS 的 GPU 終端機模擬器，以 Rust 編寫。終端機模擬採用 libghostty-vt，繪製採用 wgpu：Linux 使用 Vulkan 或 OpenGL ES，macOS 使用 Metal。

sumie 目前為預覽版，功能仍有未完善之處，各版本之間的行為也可能改變。

## 下載

0.1.10 版：

| 平台 | 檔案 |
| --- | --- |
| Linux x86_64 | [sumie-0.1.10-x86_64-linux.tar.gz](https://github.com/Zakkaus/sumie/releases/download/v0.1.10/sumie-0.1.10-x86_64-linux.tar.gz) |
| Linux aarch64 | [sumie-0.1.10-aarch64-linux.tar.gz](https://github.com/Zakkaus/sumie/releases/download/v0.1.10/sumie-0.1.10-aarch64-linux.tar.gz) |
| macOS（Apple 晶片） | [sumie-0.1.10-aarch64-macos.dmg](https://github.com/Zakkaus/sumie/releases/download/v0.1.10/sumie-0.1.10-aarch64-macos.dmg) |

下載後請以 [`SHA256SUMS`](https://github.com/Zakkaus/sumie/releases/download/v0.1.10/SHA256SUMS) 核對。其他版本見[發行頁面](https://github.com/Zakkaus/sumie/releases)。安裝步驟與 macOS Gatekeeper 警告的處理方式見[安裝](#安裝)。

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
- 可調整背景不透明度與模糊，支援 macOS 與支援的 Wayland 合成器。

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

Linux 版需要 `libwayland-client.so.0`、`libxkbcommon.so.0` 與 `libfontconfig.so.1`。預設使用 Vulkan，需要 `libvulkan.so.1` 與 Vulkan 驅動程式；若 Vulkan 無法建立繪製表面或找不到相容的介面卡，則改用 OpenGL ES 3，需要 `libEGL.so.1`、`libwayland-egl.so.1` 與驅動程式。設定 `SUMIE_GPU_BACKEND=gl` 可直接使用 OpenGL ES 3。若要使用 `xterm-sumie`，請安裝 ncurses 提供的 `tic`。

**Gentoo。** [gentoo-zh overlay](https://github.com/gentoo-zh/overlay) 提供 `x11-terms/sumie` 套件，一併安裝 terminfo、shell 整合指令稿、桌面項目與圖示：

```sh
eselect repository enable gentoo-zh
emaint sync -r gentoo-zh
emerge --ask x11-terms/sumie
```

套件關鍵字為 `~amd64` 與 `~arm64`。穩定分支的系統需先接受關鍵字，例如在 `/etc/portage/package.accept_keywords` 加入 `x11-terms/sumie ~amd64`。

**macOS。** `sumie-VERSION-aarch64-macos.dmg` 僅適用於 Apple 晶片。開啟後將 `sumie.app` 拖曳到「應用程式」。0.1.4 之後的版本以 sumie 自有的自簽憑證簽署，更早的版本使用臨時簽章（ad-hoc）。兩者都不是 Developer ID 簽章，App 也未經公證，因此下載後會被 macOS 隔離。請擇一處理：

- 先開啟 App 一次並關閉警告，再到「系統設定」的「隱私權與安全性」，按一下**強制打開**。
- 或移除隔離屬性：`xattr -dr com.apple.quarantine /Applications/sumie.app`。

若曾授予 0.1.4 或更早的版本「螢幕錄製」或「輔助使用」權限，請重設這兩項授權一次，等 macOS 詢問時再重新授予：

```sh
tccutil reset ScreenCapture io.github.zakkaus.sumie
tccutil reset Accessibility io.github.zakkaus.sumie
```

之後的版本都以同一張憑證簽署，更新時兩項授權會保留。

僅在 macOS 26 與 27 上測試。部署目標為 macOS 13.0。

## 初次使用

Linux 與 macOS 版的 sumie 都將設定存放在 `~/.config/sumie/sumie.toml`（設定了 `XDG_CONFIG_HOME` 時為 `$XDG_CONFIG_HOME/sumie/sumie.toml`）。首次啟動時若沒有這個檔案，sumie 會寫入一份，列出每個選項與預設值，全部以註解形式保留；第一個視窗頂端也會顯示這個路徑。

變更設定可透過以下任一方式：

- 設定編輯器會立即儲存每次變更。可在任何終端機執行以下指令開啟：

  ```sh
  sumie config
  ```

  在 macOS 按 `Cmd+,`、在 Linux 按 `Ctrl+,` 可在新分頁開啟。按 `↑`／`↓` 選取設定、`←`／`→` 變更值、`/` 搜尋。

  ![設定編輯器畫面，包含編號的分類分頁、方向鍵提示及設定說明區](docs/images/settings.zh-TW.png)

- 編輯 `sumie.toml`：取消註解一行、修改數值後儲存。sumie 會直接套用變更，不必重新啟動。

例如，變更字型、配色與背景不透明度：

```toml
[font]
family = "JetBrains Mono"
size = 14.0 # points: 1 px each on macOS, 96 DPI on Linux

[colors]
foreground = "#ffffff"
background = "#122738"

[window]
background-opacity = 0.8 # default 0.9; 1.0 is opaque
```

[docs/configuration.zh-TW.md](docs/configuration.zh-TW.md) 列出所有設定的型別與預設值。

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

選取、連結、搜尋、分頁與窗格、字型大小、輸入法、shell 整合、捲動、滑鼠追蹤與圖片的說明見 [docs/usage.zh-TW.md](docs/usage.zh-TW.md)。設定項目請見 [docs/configuration.zh-TW.md](docs/configuration.zh-TW.md)。

## 建置與檢查

工作區需要 Rust 1.96 以上版本與 Zig 0.17（加入 `PATH` 或以 `ZIG` 指定）。首次建置時，VT crate 會用 `curl`、`tar` 與 `shasum` 下載、驗證並解開 Ghostty。
Linux 另需 `pkg-config` 與 Wayland、xkbcommon 的開發檔案（Debian 和 Ubuntu 為 `libwayland-dev` 與 `libxkbcommon-dev`）。macOS 另需 Xcode 命令列工具。請在儲存庫根目錄執行 `cargo build --workspace --locked`。

備妥 Git、Python 3.11 以上版本、rustfmt 與 Clippy 後，在儲存庫根目錄執行 `scripts/check-all.sh`。加上 `--fast` 可略過會暫時修改原始碼的檢查。crate 邊界與 Git hook 安裝方式見 [ARCHITECTURE.md](ARCHITECTURE.md)。

## 授權

[GNU Affero 通用公眾授權條款第 3 版或更新版本](LICENSE)（`AGPL-3.0-or-later`）。
