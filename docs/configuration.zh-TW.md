# 設定 sumie

sumie 在 Linux 與 macOS 上讀取同一個 TOML 檔案。本頁列出所有設定、型別與預設值，以及讀寫該檔案的指令。

## 設定檔位置

| 平台 | 路徑 |
| --- | --- |
| Linux 與 macOS | `$XDG_CONFIG_HOME/sumie/sumie.toml` |
| 兩者皆同；`XDG_CONFIG_HOME` 未設定或不是絕對路徑時 | `~/.config/sumie/sumie.toml` |

macOS 使用與 Linux 相同的路徑，不是 `~/Library/Application Support`。

啟動時若該路徑沒有檔案，sumie 會先寫入一份再讀取設定。檔案列出所有設定，每項附一行說明與預設值，且都註解掉。第一個視窗隨即在頂端顯示該檔案，以及開啟設定編輯器的快捷鍵：

```text
Settings: ~/.config/sumie/sumie.toml · ⌘, opens the settings editor
```

sumie 不會覆寫既有的檔案，即使是空檔案或指向不存在目標的符號連結也一樣。若無法寫入，例如家目錄為唯讀，sumie 會記錄警告並以預設值執行。

## 變更設定

可透過以下任一方式：

- **設定編輯器。** 在 macOS 按 `Cmd+,`、在 Linux 按 `Ctrl+,`，即可在新分頁開啟；或在任何終端機執行 `sumie config`。每次變更都會立即寫入檔案。
- **設定檔。** 取消註解 `sumie.toml` 中的一行、修改數值後儲存。

儲存主設定檔或引入的檔案即可套用變更，不必重新啟動 sumie。設定無效時，sumie 會沿用上一份有效設定，並在視窗頂端顯示檔案、行號與欄號，直到儲存有效的設定為止。字型載入失敗時，提示列會顯示 `font.family` 的設定位置。若設定檔的符號連結指向不存在的檔案，在目標路徑建立檔案也會觸發重新載入。

以下範例變更字型、配色與不透明度：

```toml
[font]
family = "JetBrains Mono"
size = 14.0

[colors]
foreground = "#ffffff"
background = "#122738"

[window]
background-opacity = 0.8
```

### 設定編輯器

左欄每個項目下方會顯示目前的值，星號表示與預設值不同。說明欄列出 TOML 鍵名、預設值與可用值。

按 Tab、Shift+Tab 或 1–5 切換分類。用 ↑／↓ 或滑鼠滾輪選取項目，用 PgUp／PgDn 翻頁。點一下選取，再點一下編輯。按 ←／→ 調整值，或按 Enter 在原處編輯。按 `/` 可依名稱、說明或 TOML 鍵名搜尋所有分類。按 `r` 移除目前生效的設定值，改用優先順序較低的引入檔設定或內建預設值。按 Esc 或 `q` 離開。將 `settings-vim-keys` 設為 `false` 可停用 `h`、`j`、`k`、`l`。

在快捷鍵項目按 Enter 即可錄製按鍵組合。衝突的動作（包括仍生效的預設替代按鍵）會顯示名稱，其快捷鍵不會被覆寫。在 Linux 上，錄製與 Ghostty 匯入都不接受含 Super 的快捷鍵。

若另一個 sumie 正在儲存，請等儲存完成再試。若設定檔的符號連結已指向別處，請重新開啟編輯項目再儲存。

### 指令

| 指令 | 結果 |
| --- | --- |
| `sumie config` | 在此終端機開啟設定編輯器。 |
| `sumie config show --defaults` | 列出已安裝版本的所有設定與預設值。 |
| `sumie config schema` | 輸出 JSON Schema。存成 `sumie.schema.json` 放在 `sumie.toml` 旁，即可在支援 Taplo 的編輯器中使用自動補全；檔案第一行 `#:schema ./sumie.schema.json` 即指向該檔。 |
| `sumie config import ghostty [PATH]` | 從 Ghostty 複製設定；見[從 Ghostty 匯入](#從-ghostty-匯入)。 |

## 設定項目

型別：*bool* 為 `true` 或 `false`；*color* 為 `#rrggbb` 格式的字串；*choice* 為所列字串之一。未出現在設定檔中的項目會採用預設值。

### 頂層

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `copy-on-select` | bool | `true` | 放開滑鼠按鍵時，把選取的文字複製到剪貼簿；Linux 上也會寫入 primary selection。設為 `false` 時，只有複製快捷鍵會複製。 |
| `include` | list of paths | 無 | 在本檔之前讀取的檔案，路徑相對於列出它們的檔案。後引入的檔案會覆蓋先引入的；引入它們的檔案則逐鍵覆蓋所有引入檔。 |
| `language` | choice: `auto`, `en`, `zh-TW`, `zh-CN`, `ja` | `"auto"` | 設定編輯器與視窗訊息的語言。`auto` 依序讀取 `LC_ALL`、`LC_MESSAGES`、`LANG`，採用第一個非空值，無法辨識時使用英文；中文語系標籤中的 `Hans` 或 `Hant` 優先於地區。 |
| `minimum-contrast` | number, 1.0–21.0 | `1.1` | 文字的最低 WCAG 對比度。設為 `1.0` 可停用校正。 |
| `scrollback-limit` | integer, bytes | `50000000` | 捲動記錄的近似上限。調低上限可能立即刪除記錄；設為 `0` 會清除並停用捲動記錄。 |
| `settings-vim-keys` | bool | `true` | 設定編輯器除了方向鍵外，也可使用 `h`、`j`、`k`、`l`。 |

### `[font]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `family` | string | `"monospace"` | 終端機字格使用的字型家族。macOS 上，未安裝的家族會改用系統等寬字型，並以提示列顯示替代字型。 |
| `size` | number, above 0 and at most 200 | `15.0` | 文字大小，以點為單位；見[字型大小單位](#字型大小單位)。 |
| `weight` | integer, 100–900 | platform matching | 主要與替代字型的 CSS 字重。 |
| `hinting` | choice: `off`, `light`, `normal` | `"light"` | 字符網格對齊，有助於低 DPI 顯示器上的易讀性。 |

粗體與斜體優先使用同一字型家族的對應樣式，不改變字格大小。

### `[cursor]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `style` | choice: `block`, `bar`, `underline` | `"block"` | 游標形狀。 |
| `blink` | bool | `true` | 視窗取得焦點時閃爍。 |

終端機程式可用 DECSCUSR 覆寫形狀與閃爍設定，直到重設為止。視窗失焦時，可見的游標改為不閃爍的空心方框。

### `[colors]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `foreground` | color | `"#cccccc"` | 預設文字色。macOS 上也會作為視窗標題的顏色。 |
| `background` | color | `"#0c0c0c"` | 終端機的預設背景色。 |
| `cursor` | color | `"#cccccc"` | 游標色。未設定時，游標採用前景色。 |
| `selection-foreground` | color | `"#cccccc"` | 選取文字的顏色。 |
| `selection-background` | color | `"#444444"` | 選取範圍的背景色。 |
| `palette` | list of 16 colors | Campbell | ANSI 配色 0 至 15，依索引順序。須設定全部 16 個。 |

預設值為 Windows Terminal 的 Campbell 配色。

### `[images]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `thumbnail-rows` | integer, 0–65535 | `3` | 新圖片以原始大小放置時的高度上限，以列為單位。設為 `0` 可停用縮圖。 |

### `[shell]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `integration` | bool | `true` | 回報提示字元與工作目錄，並讓 SSH 使用 `xterm-256color`。 |

### `[window]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `padding-x` | integer, 0–65535 | `4` | 各窗格左右兩側的內距，以邏輯畫素為單位。 |
| `padding-y` | integer, 0–65535 | `6` | 各窗格上下兩側的內距，以邏輯畫素為單位。 |
| `padding-color` | choice: `background`, `extend` | `"background"` | `background` 以預設背景色填滿內距。`extend` 將最外側字元格的背景色延伸到內距，與 Ghostty 的 `window-padding-color = extend` 相同；含預設背景字元格或 Powerline 符號的列仍使用預設背景色。兩種模式都會將整格以外剩餘的畫素平均分配到格線兩側。 |
| `background-opacity` | number, 0.0–1.0 | `0.9` | 預設背景、窗格內距與分割間隙的不透明度。文字、分頁列及終端機程式設定的背景色維持原色。低於 `1.0` 時可透出後方的桌面。 |
| `titlebar-color` | choice: `background`, `system` | `"background"` | 僅 macOS；見[標題列](#標題列macos)。Linux 接受此設定但會忽略。 |
| `background-blur` | bool | `true` | 模糊半透明視窗後方的內容。Linux 需要 Wayland 合成器宣告支援 `ext-background-effect-v1`；否則視窗仍為半透明，但不會模糊。macOS 與其他終端機一樣使用視窗伺服器的私有呼叫。 |
| `confirm-close` | bool | `true` | 關閉仍在執行前景程式的視窗、分頁或窗格前先確認；在 macOS 上結束 sumie 時，所有視窗只確認一次。 |

按 `y` 確認關閉，按 Enter 取消。macOS 上，Cmd+Q 與「結束」選單也會詢問，但登出或關機時不詢問。

### `[scroll]`

| 鍵 | 型別 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `smooth` | bool | `true` | 以畫素捲動歷史記錄，觸控板帶有動能滑行。設為 `false` 時逐列捲動。 |
| `wheel-lines` | integer, 1–255 | `3` | 滾輪每格捲動歷史記錄的行數；在 `less` 等程式中，則是每格送出的方向鍵次數。 |

### `[keybinds]`

每個鍵是一項動作，值為單一按鍵組合，例如 `"Ctrl+Shift+T"`。修飾鍵為 `Ctrl`、`Alt`、`Shift` 與 `Super`；macOS 上 `Super` 即 Command。`+` 請寫成 `Plus`。設定某項動作會取代其所有內建組合。

動作包括 `copy`、`paste`、`search`、`settings`、`new-tab`、`new-window`、`close-pane`、`next-tab`、`previous-tab`、`move-tab-left`、`move-tab-right`、`tab-1` 至 `tab-8`、`last-tab`、`split-right`、`split-down`、`focus-left`、`focus-right`、`focus-up`、`focus-down`、`resize-left`、`resize-right`、`resize-up`、`resize-down`、`zoom-pane`、`font-increase`、`font-decrease`、`font-reset`、`page-up` 與 `page-down`。`sumie config show --defaults` 會列出每項動作在目前平台上的預設組合。

## 標題列（macOS）

`window.titlebar-color` 決定標題列的外觀：

- `"background"`（預設）以終端機背景色繪製標題列，並套用視窗的不透明度與模糊，使標題列與終端機看起來是同一面，沒有分隔線。標題置中，使用 `colors.foreground` 顏色；視窗控制項會依背景選用淺色或深色外觀，無視系統外觀。
- `"system"` 保留系統標題列。不透明視窗跟隨系統外觀，淺色模式下為白色；半透明視窗則依背景選用淺色或深色外觀。

Linux 將視窗裝飾交由合成器處理，並忽略此設定。儲存後即套用變更。

## 字型大小單位

`font.size` 以點為單位。macOS 上一點等於一個邏輯畫素，與 Terminal.app 和 Ghostty 相同，因此 `size = 13` 即 13 pt。Linux 上以 96 DPI 換算，一點為 1/72 吋，因此 `size = 15` 會繪製成 20 個邏輯畫素。縮放快捷鍵每次調整 1 pt，並限制在 4–200 pt；見[使用說明](usage.zh-TW.md#字型大小)。

## 從 Ghostty 匯入

`sumie config import ghostty [PATH]` 會從 Ghostty 複製字型、配色、內距顏色與快捷鍵。未指定路徑時，Linux 會在 `$XDG_CONFIG_HOME/ghostty`（預設為 `~/.config/ghostty`）依序尋找 `config.ghostty`、`config`，並讀取先找到的檔案。macOS 則相反，先讀 `config` 再讀 `config.ghostty`，依此順序讀取 XDG 目錄，再讀 `~/Library/Application Support/com.mitchellh.ghostty`。指定路徑時只讀取該檔案。

sumie 只會寫入尚未設定的項目，遇到衝突的快捷鍵會略過，並列出所有略過的行。重複的單值設定、同一索引的色碼或同一按鍵組合的設定，都取最後一筆。`font-family` 則取最後一次重設後指定的第一個字型。`theme` 最先讀取，因此設定檔會蓋過它；絕對路徑直接讀取，名稱則先找 `$XDG_CONFIG_HOME/ghostty/themes`，再找 Ghostty 安裝的主題（macOS 為 `/Applications/Ghostty.app/Contents/Resources/ghostty/themes`，Linux 為 `/usr/share/ghostty/themes`）。找不到的主題和 `light:…,dark:…` 的組合會略過。不讀取引入檔和連續按鍵的快捷鍵。

## 環境變數覆寫

比對字型時，`SUMIE_FONT`、`SUMIE_FONT_PX`（邏輯畫素）、`SUMIE_FONT_WEIGHT` 和 `SUMIE_FONT_HINTING` 會覆寫設定檔。
