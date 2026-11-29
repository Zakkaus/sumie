# sumie

[English](README.md)

sumie 是適用於 Linux Wayland 與 macOS 的 GPU 終端機模擬器，目前為預覽版。sumie 以 Rust 編寫，採用 libghostty-vt 與 wgpu。

在 Linux Wayland 上，按住滑鼠左鍵拖曳可選取文字。程式未追蹤滑鼠時，雙擊可選取字詞或完整網址，三擊可選取整個邏輯行（包含自動折行的部分）。雙擊或三擊後繼續拖曳，會以字詞或邏輯行為單位擴大選取範圍。放開左鍵時，會將選取的文字複製到剪貼簿；若合成器支援 primary selection，也會複製到 primary selection。按 Ctrl+Shift+C 可再次複製到剪貼簿，按 Ctrl+Shift+V 可從剪貼簿貼上。

按住 Ctrl+Alt（macOS 為 Ctrl+Option）用左鍵拖曳，可在程式開啟滑鼠追蹤時照常選取矩形區塊。複製時每個畫面列各佔一行，去除行尾空格；碰到寬字元的任一字元格時，會複製整個字元。

在終端機窗格按中鍵可貼上 primary selection。程式開啟滑鼠追蹤時，中鍵事件會送給程式。合成器未提供 primary-selection 協定時，無法用中鍵貼上。

在 Wayland 上，OSC 8 連結預設顯示淡色點線。自動辨識的網址只在滑鼠停留時顯示點線。按住 Ctrl 時，滑鼠指標變成手形，連結提示改為實線，換行處也適用。終端機程式指定的底線樣式與顏色不變。

按住 Ctrl 點選連結，放開左鍵時會透過 `xdg-open` 開啟，並保留原有選取範圍；拖到另一個字元格則會選取文字。即使程式開啟滑鼠追蹤，這兩種操作仍然有效。sumie 不會開啟裸路徑、遠端 `file:` 網址、不在允許清單內的 URI，或含有控制字元或雙向文字控制符號的 URI。

如果 OSC 8 連結的文字與目標不同，按住 Ctrl 將指標移到連結上，窗格的提示列會顯示目標 URI。

按 Ctrl+Shift+F（macOS 為 Cmd+F）可搜尋畫面與捲動記錄。搜尋會接續自動換行的文字，只有搜尋字串含大寫字母時才區分大小寫。結果由舊到新編號。按 Enter 或 F3 可跳到較舊的結果，同時按住 Shift 則跳到較新的結果。按 Escape 會關閉搜尋列，畫面留在目前的位置。

畫面在底部時才會跟隨新輸出。在終端機輸入會回到底部。

在搜尋欄按 Ctrl+A 可選取整段搜尋文字。輸入或貼上會取代選取的文字；Backspace 會刪除選取的文字，未選取時則刪除一個字素叢集。左右方向鍵每次移動一個字素叢集，Home 和 End 分別移至開頭和結尾。Ctrl+Backspace 刪除前一個字詞。Ctrl+V 或 Shift+Insert 從剪貼簿貼上，每個換行會轉成一個空格。

在 Wayland 上，按 Ctrl+Shift+T 可新增分頁。按 Ctrl+Shift+E 可在目前窗格右側開啟新窗格，按 Ctrl+Shift+O 則在下方開啟。在兩個平台上，新分頁與新窗格都會沿用目前窗格透過 OSC 7 回報的本機目錄；若沒有可用的目錄，則從 `$HOME` 開始。視窗的第一個 shell 從 `$HOME` 開始。

點選窗格即可輸入。未開啟搜尋時，預設以 Ctrl+Shift+方向鍵切換到相鄰窗格；這組綁定生效時，即使只有一個窗格，按鍵也不會送給前景程式。錄製快捷鍵時，設定編輯器會收到按鍵。搜尋欄開啟時，預設的左右切換鍵改為移動搜尋游標。

拖曳分隔線或按 Ctrl+Shift+Alt+方向鍵可調整大小。按 Ctrl+Shift+Z 可讓目前窗格填滿分頁，再按一次即可還原。按 Ctrl+Shift+W 或結束 shell 會關閉目前窗格，原來的空間由同一次分割的另一側接手。關閉最後一個窗格時會關閉分頁，關閉最後一個分頁時會關閉視窗。

按 Ctrl+Tab 或 Ctrl+PageDown 切換到下一個分頁，按 Ctrl+Shift+Tab 或 Ctrl+PageUp 切換到上一個。Alt+1 至 Alt+8 依位置選取分頁，Alt+9 選取最後一個。按 Ctrl+Shift+PageUp 或 Ctrl+Shift+PageDown 可將目前分頁向左或向右移動。

開啟第二個分頁後才會顯示分頁列。點選分頁或在分頁列上捲動滾輪可切換分頁。空間不足以維持標題可讀時，分頁列會捲動，讓目前分頁保持可見。

按最後一個可見分頁旁的 **+** 可新增分頁。標題旁的圓點表示該分頁在背景收到輸出，切換到該分頁後圓點便會消失。按中鍵可關閉分頁，也可按目前分頁或指標所在分頁上的 **×**。

按 Ctrl+= 或 Ctrl++ 可放大終端機字型，按 Ctrl+- 可縮小，每次調整 1 pt，範圍為 4 至 200 pt。同一視窗的所有分頁共用字型大小；字元網格會重新排列，視窗尺寸不變。按 Ctrl+0 或修改設定檔中的 `[font].size` 可還原為設定值。

macOS 版終端機使用 Metal，並讀取與 Linux 版相同路徑的 `sumie.toml`。按 Cmd+C、Cmd+V 可複製與貼上，Cmd+T 新增分頁，Cmd+E 向右分割窗格，Cmd+O 向下分割窗格，Cmd+W 關閉目前窗格。按 Cmd+=、Cmd+- 可縮放字型，Cmd+0 還原大小。Cmd+1 至 Cmd+8 依位置選取分頁，Cmd+9 選取最後一個分頁。Cmd+方向鍵切換窗格，Cmd+Shift+Return 讓目前窗格填滿分頁，再按一次即可還原。

拖曳只選取文字，不會複製；Cmd+點選可開啟連結。程式若開啟滑鼠追蹤，按住 Option 拖曳可將左鍵拖曳事件交給程式。輸入時，左 Option 是 Meta，右 Option 輸入鍵盤配置的字元，包括 dead key。輸入法可在游標處組字。

在 macOS 開啟系統的「減少動態效果」後，歷史記錄會逐行捲動，不再滑行。在 Wayland 上，若合成器支援，輸入法可在游標處組字，也可使用非整數比例縮放。

終端機會為組字中的文字加上底線。輸入法若選取其中一段，該段改用反白顯示。只有確認送出的文字才會交給終端機內的程式。

首次啟動時，sumie 使用 ncurses 的 `tic` 將 `xterm-sumie` 安裝到 `$XDG_DATA_HOME/sumie/terminfo`（預設為 `~/.local/share/sumie/terminfo`）。項目遺失或內附的原始碼有變更時，sumie 會重新編譯；若無法安裝，則以 `TERM=xterm-256color` 啟動 shell。

登入 shell 為 bash、zsh 或 fish 時，sumie 會將整合指令稿安裝到 `$XDG_DATA_HOME/sumie/shell-integration`，不會修改既有的啟動檔。指令稿會標記提示字元與指令（OSC 133），並回報工作目錄（OSC 7）。整合後的 `ssh` 只在連線時使用 `TERM=xterm-256color`，並要求轉送 `COLORTERM` 與 `TERM_PROGRAM`；伺服器必須透過 `AcceptEnv` 允許這兩個變數。在 `[shell]` 設定 `integration = false` 可停用整合，不改變 `ssh` 的行為。子行程也會取得 `FORCE_HYPERLINK=1`（已自行設定時不覆寫），讓 Claude Code 這類依終端機名稱判斷是否支援超連結的工具送出 OSC 8 連結。

在兩個平台上，視窗有鍵盤焦點時，目前窗格的程式可透過 OSC 52 將最多 1 MiB 的解碼資料寫入一般剪貼簿；macOS 只接受 UTF-8。sumie 不允許透過 OSC 52 讀取剪貼簿。OSC 0 與 OSC 2 會移除控制字元和 Unicode 格式字元，再更新視窗標題。CSI 22 與 CSI 23 可儲存和還原標題，最多保留 10 筆。

在 Wayland 上，程式可從未顯示於作用中視窗的窗格送出桌面通知。在兩個平台上，OSC 9;4 都可在分頁列顯示進度；只有一個分頁時，進度會顯示在視窗頂端。

滾輪與觸控板會以裝置畫素為單位平順捲動歷史記錄，觸控板在手指離開後還會順勢滑行一小段。目前窗格顯示搜尋列或設定檔提示列時，或在 `[scroll]` 設定 `smooth = false` 時，歷史記錄會逐行捲動（`smooth` 預設為 `true`）。滾輪每格捲動的行數由 `[scroll]` 的 `wheel-lines` 設定（預設 3）。

程式若開啟滑鼠追蹤，滾輪事件會送給程式。`less` 等使用替代螢幕的程式若未追蹤滑鼠，且已開啟模式 1007（預設開啟），滾輪每格會送出三次方向鍵。畫面移動滿一整行時會清除選取範圍。

程式追蹤滑鼠時，直接拖曳可選取終端機文字，程式不會收到滑鼠事件。若只點一下，程式會在放開左鍵時收到按下和放開兩個事件。按住 Alt（macOS 上為 Option）拖曳，程式就會收到拖曳事件，但事件不帶 Alt。
在 Linux 上，Ctrl+Alt 搭配左鍵單擊不會送給程式。程式追蹤滑鼠時，按住 Ctrl+Alt 從窗格留白處開始拖曳，仍會一般選取，不會選取矩形。

程式可透過 Kitty 圖形協定顯示 PNG、RGB 與 RGBA 圖片。兩個平台都支援直接傳輸，也可透過 SSH 傳送。

本機檔案傳輸（`t=f`、`t=t`）僅適用於 Linux，只接受 `/tmp` 或 `/dev/shm` 下位於 tmpfs、ramfs 或 devtmpfs 的一般檔案，每個檔案上限為 320 MiB。路徑必須是絕對路徑，不能經過符號連結，檔案也不能有多個硬連結。兩種傳輸都不會刪除來源檔，傳送端須在收到回覆後刪除。若圖片在其他位置，或 `/tmp` 位於磁碟上，請直接傳送圖片資料。

程式可透過 Kitty 圖形協定傳送動畫影格、合成影格及控制播放。縮圖與放大檢視都會顯示目前的影格。播放影片可執行 `mpv --vo=kitty FILE`，使用 mpv 預設的直接傳輸模式。sumie 不支援共用記憶體傳輸（`t=s`）。

在主螢幕上，跟隨文字排列且高度超過三列的圖片會顯示為縮圖。使用替代螢幕時，或程式指定圖片尺寸、自行移動游標、使用相對定位或 Unicode 佔位字元時，終端機會保留圖片大小。點選縮圖即可在窗格內放大檢視，即使程式追蹤滑鼠也不必按修飾鍵。按 Esc 或再點一次即可關閉。

在 `[images]` 中設定 `thumbnail-rows` 可調整新圖片的高度上限。使用 `timg --grid` 時請設為 `0`：它在主螢幕上依原圖大小計算格線位置，縮圖會打亂排列。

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
| `background-opacity` | `1.0` | 預設背景、窗格內距與窗格間隙的不透明度，範圍從 `0.0`（完全透明）到 `1.0`（完全不透明）。文字、分頁列及程式指定的背景色不受影響。 |
| `background-blur` | `false` | 若 Wayland 合成器透過 `ext-background-effect-v1` 提供模糊效果，開啟此設定即可模糊半透明視窗後方的內容。不支援時仍可使用透明背景。 |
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

執行 `sumie config import ghostty [PATH]` 可匯入 Ghostty 的字型、配色與快捷鍵。未指定路徑時，Linux 會在 `$XDG_CONFIG_HOME/ghostty`（預設為 `~/.config/ghostty`）依序尋找 `config.ghostty`、`config`，並讀取先找到的檔案。macOS 則先讀 `config` 再讀 `config.ghostty`，依此順序讀取 XDG 目錄，再讀 `~/Library/Application Support/com.mitchellh.ghostty`。指定路徑時只讀取該檔案。

sumie 只會寫入尚未設定的項目，遇到衝突的快捷鍵會略過，並列出所有略過的行。重複的單值設定、同一索引的色碼或同一按鍵組合的設定，都取最後一筆。`font-family` 則取最後一次清空後指定的第一個字型。`theme` 最先讀取，所以設定檔會蓋過它；絕對路徑直接讀取，名稱則先找 `$XDG_CONFIG_HOME/ghostty/themes`，再找 Ghostty 安裝的主題（macOS 為 `/Applications/Ghostty.app/Contents/Resources/ghostty/themes`，Linux 為 `/usr/share/ghostty/themes`）。找不到的主題和 `light:…,dark:…` 的組合會略過。不讀取引入檔和連續按鍵的快捷鍵。

`size` 以 96 DPI 下的點數為單位。執行 `sumie config show --defaults` 可檢視所有選項與預設值。
要啟用編輯器自動補全，請在設定目錄執行 `sumie config schema > sumie.schema.json`。
比對字型時，`SUMIE_FONT`、`SUMIE_FONT_PX`（邏輯畫素）、`SUMIE_FONT_WEIGHT` 和 `SUMIE_FONT_HINTING` 優先於設定檔。

## 授權

[GNU Affero 通用公眾授權條款第 3 版或更新版本](LICENSE)（`AGPL-3.0-or-later`）。
