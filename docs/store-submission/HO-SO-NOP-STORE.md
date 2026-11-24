# Hồ sơ nộp Microsoft Store — Lumina Desktop Widgets 0.1.8 + add-on Lumina Pro

Ngày lập: 2026-11-17 · Nhà phát hành: MTD Studio · Store ID app: `9N1538015F2P`

Tài liệu gồm 4 phần: (A) kết quả audit, (B) hồ sơ app để dán vào Partner Center,
(C) hồ sơ add-on Lumina Pro, (D) checklist trước khi bấm Submit.
Phần B và C là văn bản copy-paste. Phần A cho biết cái gì còn chặn việc nộp.

---

## A. Kết quả audit (2026-11-17)

### A1. Đã kiểm tra và đạt

| Hạng mục | Kết quả |
|---|---|
| `cargo test --locked` (native-dock) | **286 đạt, 0 lỗi, 12 ignored** (ignored là test chẩn đoán mạng/thủ công) |
| `node scripts/check-safe.mjs` | Đạt. Không có PowerShell helper, không inject input, không liệt kê tài khoản cục bộ |
| Gói MSIX | **Gói nộp (dựng lại 2026-11-17):** `native-dock/target/store-final-018/LuminaDesktopWidgets-0.1.8-x64.msix`, SHA-256 `6145ed8200592c918e15d8b0e9a3ff6d9abfc75ab3b294e6bb2c956f9e685e73`, dựng từ `cargo build --release --locked --features store --target-dir native-dock/target/store-build`. Gói cũ `store-validation-018` không còn dùng để nộp |
| Manifest | Identity `MTDStudio.LuminaDesktopWidgets`, Version `0.1.8.0`, x64, Publisher `CN=F6CFEAEE-…9656`. Khớp `Cargo.toml` và `package.json` (0.1.8) |
| Binary mới nhất | Không có file nguồn `.rs` nào mới hơn `lumen.exe` trong gói, nên gói phản ánh mã hiện tại |
| Capability | `runFullTrust` (restricted, cần giải trình, xem B5) và `location` (Weather, chỉ khi người dùng bấm Use my location) |
| Ngôn ngữ | `en-US`, `vi-VN` khớp hai listing |
| Cổng tính năng bản Store | `is_msix_package()` tắt: tự cập nhật từ GitHub, nút bật khởi động cùng Windows (registry Run), fast-startup qua Task Scheduler, nút nâng cấp $4.99. Giao diện hiện "Updates are managed by Microsoft Store" |
| Mua add-on | `store_pro.rs` dùng `StoreContext` (`GetAppLicenseAsync`, `GetAssociatedStoreProductsByInAppOfferTokenAsync`, `RequestPurchaseByInAppOfferTokenAsync`, khởi tạo HWND). Token `lumina_pro`. Hủy mua hoặc không có tài khoản Store vẫn dùng được bản miễn phí |
| Chính sách riêng tư | `docs/PRIVACY.txt` (cập nhật 2026-11-17) khớp hành vi mã: không analytics, không gửi log/ghi chú, Weather làm tròn tọa độ 2 chữ số, MET Norway nhận IP |
| Bản quyền bên thứ ba | Đủ license cho crate Rust, Lucide icon (SVG vendored) |

### A2. Việc CHẶN nộp (phải làm trước khi Submit)

| # | Vấn đề | Cách xử lý |
|---|---|---|
| 1 | **Chưa chạy WACK cho 0.1.8.0.** Kết quả hiện có chỉ cho 0.1.7.0 | Chạy lại WACK trên MSIX 0.1.8 (đã ký thử), lưu báo cáo |
| 2 | **Add-on `lumina_pro` chưa được tạo trong Partner Center** và chưa có Store ID | Tạo theo phần C trước, ghi lại Store ID |
| 3 | **Chưa kiểm thử mua/hủy/khôi phục** bằng bản liên kết Store (cần sideload bản associate với app hoặc flight) | Làm theo checklist D2 và lưu ảnh chụp |
| 4 | **Chưa có IARC rating** | Điền bảng hỏi theo B6 |
| 5 | **Trạng thái ngay sau khi Windows từ chối vị trí chưa có bằng chứng** (`location-check.md`) | Chạy lại trên 0.1.8 bằng tài khoản thử hoặc VM, chụp dòng trạng thái dưới nút Use my location |

### A3. Rủi ro chứng nhận (nên xử lý, không chắc chặn)

| # | Rủi ro | Mức | Đề xuất |
|---|---|---|---|
| 1 | **Mã tự cập nhật từ GitHub vẫn nằm trong binary Store** (`update.rs`, 955 dòng, host `api.github.com`, `nhatnguyends/Lumen`). Đã bị chặn lúc chạy khi `is_msix_package()`, nhưng người rà soát tĩnh có thể thấy. Chính sách Store cấm app tự cập nhật ngoài Store | Trung bình | Biên dịch bản Store với cargo feature (ví dụ `store`) để loại `update.rs`. Nếu chưa làm kịp, nêu rõ trong Notes for certification (B7) rằng mã này bị vô hiệu hóa trong package |
| 2 | **WACK "Blocked executables"** báo `CreateProcessW`, `ShellExecuteW`, `ShellExecuteExW` (0.1.7). Đây là test tùy chọn, và việc mở lối tắt do người dùng chọn là chức năng cốt lõi của App Dock | Thấp | Giữ giải trình ở B5. Kiểm tra bản 0.1.8 xem còn import nào có thể bỏ |
| 3 | **Ba danh tính khác nhau trong hồ sơ**: tác giả `LICENSE.txt` và `Cargo.toml` là "Nhat Ng", tài khoản update là `nhatnguyends`, privacy gist thuộc `hoangmanhtruong-uet-dev`, support thuộc `mtruongforwork`, nhà phát hành là "MTD Studio" | Trung bình | Thống nhất: dùng một trang support và một URL privacy ổn định thuộc MTD Studio. Cập nhật tên bản quyền trong `LICENSE.txt` nếu MTD Studio là chủ sở hữu. Reviewer thường kiểm tra link hoạt động và khớp tên publisher |
| 4 | **Privacy policy đặt trên GitHub Gist** | Thấp-TB | Chấp nhận được về kỹ thuật, nhưng gist có thể bị xóa/đổi chủ. Nên chuyển sang GitHub Pages hoặc repo support. Gist hiện tại phải trùng nội dung `docs/PRIVACY.txt` (mở link kiểm tra trước khi nộp) |
| 5 | **Gói MSIX chứa license Node, vite, rolldown, typescript, koffi** (~0,3 MB) dù bản Store không chứa các thành phần đó. `THIRD-PARTY-NOTICES` vì vậy nói quá về thành phần có trong app | Thấp | Lọc `LICENSES/` trong `scripts/package-msix.mjs` theo `inventory.json` cho bản Store |
| 6 | **Weather chỉ hỗ trợ Việt Nam và Anh nhưng listing bán toàn cầu** | Trung bình (mô tả chính xác, chính sách 10.1) | Đã nêu trong mô tả. Đề xuất đưa "Vietnam and UK" lên ngay mô tả ngắn, hoặc cân nhắc giới hạn thị trường |
| 7 | **Logo thô**: chỉ có một kích thước mỗi logo (StoreLogo 50×50, Square44 44×44, Square150 150×150, Wide 310×150) | Thấp | Thêm biến thể scale-200/400 và `targetsize` để icon sắc nét trên màn hình DPI cao |
| 8 | Bản Store **không có tùy chọn khởi động cùng Windows** (không có `windows.startupTask` trong manifest) | Thấp | Không nêu tính năng này trong listing. Nếu muốn, thêm `desktop:Extension Category="windows.startupTask"` ở bản sau |
| 9 | `license.rs` còn mô tả cũ ($4.99, ID `9NBLGGH42TH0`) cho bản portable. Mô hình bán khác với bản Store (miễn phí toàn bộ + $2.99 mặt đồng hồ) | Thấp | Đã bị vô hiệu hóa trong package (`open_store_purchase` trả `false`). Dọn comment hoặc tách để tránh nhầm khi review mã |
| 10 | Chỉ có **1 ảnh chụp màn hình** (1920×1080) | Thấp | Store cho phép tới 10. Chuẩn bị tối thiểu 4 ảnh (B4) |
| 11 | Nhiều thư mục `store-*` trong `native-dock/target/` | Rất thấp | Dọn bản cũ để tránh nộp nhầm gói |
| 12 | `partner-center.md` **bị hỏng**: toàn bộ nội dung `app.md` bị chèn giữa URL privacy ở dòng 15 | Thấp | Đã sửa cùng lượt này. Dùng tài liệu này làm nguồn chính |

### A4. Trạng thái xử lý (cập nhật sau lượt fix)

| Mục | Trạng thái |
|---|---|
| A3-1 mã tự cập nhật | **Đã xử lý.** Thêm feature `store` (`native-dock/src/update_store.rs` thay `update.rs`). Binary Store không còn chuỗi `api.github.com` hay `nhatnguyends` (kiểm bằng `strings`). Câu cuối B5 giờ đúng, giữ nguyên |
| A3-2 WACK blocked executables | Chưa đổi. `CreateProcess/ShellExecute` còn cho App Dock. Giữ giải trình |
| A3-3 danh tính | **Đã xử lý:** giữ credit Nhat Ng (MIT bắt buộc giữ thông báo bản quyền gốc) và thêm dòng MTD Studio cho phần chỉnh sửa. Trước đó: Chuỗi "By Nhat Ng · MIT" trong General Settings, `LICENSE.txt`, `Cargo.toml`, notices vẫn ghi Nhat Ng. Tôi không tự đổi tên chủ sở hữu bản quyền |
| A3-4 privacy URL | **Đã xử lý.** https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html (song ngữ, từ `docs/PRIVACY.txt`); README support đã trỏ về đây |
| A3-5 license thừa | **Đã xử lý.** Gói không còn thư mục `LICENSES/npm`, `node`, các dòng tương ứng trong notices và `inventory.json` (0 file; 233 mục thay vì ~330) |
| A3-6 phạm vi Weather | Đã đưa lên mô tả ngắn (B2, B3) |
| A3-7 logo | **Đã xử lý.** Thêm bản scale-200 và scale-400 cho 4 logo, scale-200 cho splash |
| A3-8 startup task | Không làm (chưa cần). Listing không nêu tính năng này |
| A3-9 `license.rs` | **Đã xử lý.** Ghi rõ module chỉ cho bản portable |
| A3-10 ảnh | Đã tạo `store-listing-icon-300.png` (300×300). Vẫn cần 3 ảnh chụp thật |
| A3-11 thư mục cũ | Chưa xóa (bạn quyết). Chỉ nộp `store-final-018` |

Việc A2 (WACK, tạo add-on, thử mua, IARC, ảnh trạng thái từ chối vị trí) yêu cầu
Partner Center hoặc thao tác trên máy của bạn nên chưa làm. Lệnh WACK:
`"C:\Program Files (x86)\Windows Kits\App Certification Kitppcert.exe"` (chạy bằng quyền admin,
trên gói đã ký thử).

---

## B. Hồ sơ app (dán vào Partner Center)

### B1. Thông tin sản phẩm

| Trường | Giá trị |
|---|---|
| Product name | Lumina Desktop Widgets |
| Publisher display name | MTD Studio |
| Store ID | 9N1538015F2P |
| Package | `store-final-018/LuminaDesktopWidgets-0.1.8-x64.msix` (version 0.1.8.0, x64, Windows 10 1809 trở lên) |
| Category | Utilities & tools (hoặc nhóm Personalization gần nhất nếu có) |
| Giá | Free (có mua trong ứng dụng tùy chọn, add-on Lumina Pro) |
| Thị trường | Tất cả thị trường khả dụng |
| Visibility | Public, Publish ngay sau khi chứng nhận |
| Privacy policy URL | https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html (GitHub Pages, tạo 2026-11-17, đã kiểm tra trả về 200) |
| Website / Support | https://github.com/mtruongforwork/lumina-desktop-widgets-support |
| Copyright | © 2026 MTD Studio (gốc: © 2026 Nhat Ng, MIT) |
| System requirements | Windows 10 (1809) hoặc 11, x64. Không cần quyền quản trị |

### B2. Listing tiếng Anh (en-US)

**Title:** Lumina Desktop Widgets

**Short description** (đề xuất mới, nêu phạm vi Weather ngay từ đầu):

> App dock and desktop widgets for clocks, notes, calendar, Pomodoro, system info, music controls and weather (Vietnam and UK).

**Description**

> Build a desktop that puts your apps and everyday information within reach. Pin and group shortcuts in App Dock, arrange widgets to fit your layout, and adjust palettes and opacity. Widget Manager lets you enable only the widgets you want.
>
> WIDGETS
> • Two independent clocks, a calendar, sticky notes and a Pomodoro timer
> • System Monitor for CPU, memory and disk, plus battery information
> • Control Center with supported Windows sound and display controls
> • Music: shows and controls the active Windows media session from a compatible player
> • Weather: forecasts from MET Norway for Vietnam and the United Kingdom. Choose a city, or optionally use Windows location
>
> PRIVACY
> Notes and settings stay on your device. There is no account, no analytics and no ads. Location is requested only when you choose "Use my location".
>
> LANGUAGES
> Weather and Widget Manager are available in English and Vietnamese. Some specialist settings currently appear in English.
>
> OPTIONAL PURCHASE
> Lumina Pro is a one-time purchase that adds three clock faces: Studio Analog, Neon Flip and Minimal Digital. Everything else is free.

**What's new in this version**

> Optional Lumina Pro add-on with three extra clock faces. Updated privacy notice. Stability and rendering improvements.

**Search terms** (tối đa 7): `desktop widgets`, `app dock`, `clock`, `Pomodoro`, `sticky notes`, `weather`, `system monitor`

**Product features** (tối đa 20 dòng, mỗi dòng ≤ 200 ký tự):
1. App Dock with pinned and grouped shortcuts
2. Two independent desktop clocks with several faces
3. Calendar, sticky notes and Pomodoro timer
4. CPU, memory, disk and battery monitor
5. Control Center for supported sound and display controls
6. Music widget for the active Windows media session
7. Weather from MET Norway for Vietnam and the UK
8. Adjustable palettes, opacity and glass effect
9. English and Vietnamese interface for Weather and Widget Manager
10. No account, no analytics, data stored locally

### B3. Listing tiếng Việt (vi-VN)

**Tên:** Lumina Desktop Widgets

**Mô tả ngắn**

> Dock ứng dụng và widget cho đồng hồ, ghi chú, lịch, Pomodoro, thông tin hệ thống, điều khiển nhạc và thời tiết (Việt Nam, Anh).

**Mô tả**

> Xây dựng màn hình desktop đặt ứng dụng và thông tin hằng ngày ngay trong tầm tay. Ghim và nhóm lối tắt trong App Dock, sắp xếp widget theo bố cục của bạn, chỉnh bảng màu và độ trong suốt. Widget Manager cho phép bật đúng những widget bạn cần.
>
> WIDGET
> • Hai đồng hồ độc lập, lịch, ghi chú và bộ hẹn giờ Pomodoro
> • System Monitor theo dõi CPU, RAM, dung lượng đĩa và pin
> • Control Center với các điều khiển âm thanh và màn hình tùy thiết bị
> • Music: hiển thị và điều khiển phiên phát Windows đang hoạt động từ trình phát tương thích
> • Weather: dự báo từ MET Norway cho Việt Nam và Vương quốc Anh. Chọn thành phố hoặc tùy chọn dùng vị trí Windows
>
> QUYỀN RIÊNG TƯ
> Ghi chú và cài đặt lưu trên thiết bị. Không cần tài khoản, không phân tích dữ liệu, không quảng cáo. Vị trí chỉ được yêu cầu khi bạn chọn "Use my location".
>
> NGÔN NGỮ
> Weather và Widget Manager có tiếng Anh và tiếng Việt. Một số màn hình cài đặt chuyên biệt hiện dùng tiếng Anh.
>
> MUA TÙY CHỌN
> Lumina Pro là gói mua một lần, bổ sung ba mặt đồng hồ Studio Analog, Neon Flip và Minimal Digital. Mọi tính năng còn lại miễn phí.

**Có gì mới:** Thêm gói Lumina Pro tùy chọn với ba mặt đồng hồ. Cập nhật thông báo quyền riêng tư. Cải thiện độ ổn định và hiển thị.

**Từ khóa:** `widget Windows`, `dock ứng dụng`, `đồng hồ`, `Pomodoro`, `ghi chú`, `thời tiết`, `giám sát hệ thống`

### B4. Ảnh và đồ họa

| Loại | Yêu cầu Store | Hiện có | Việc cần làm |
|---|---|---|---|
| Screenshot desktop | 1366×768 trở lên, 1–10 ảnh, PNG | `desktop-widgets.png` (1920×1080) | Thêm 3 ảnh: Widget Manager, các mặt đồng hồ, Weather settings (chọn Hanoi/London). Dùng ghi chú và nhạc mẫu. Không để lộ tài khoản, chat, file cá nhân |
| App tile icon (1:1) | 300×300 PNG | Chưa thấy | Tạo từ `resources/lumen.ico` |
| Store logo trong gói | 50×50 | Có | OK (xem A3-7) |
| Poster 2:3 / Box art | Tùy chọn (720×1080 / 1080×1080) | Chưa có | Tùy chọn, tăng khả năng được đề xuất |

Chú thích đề xuất cho ảnh 1:
- EN: Arrange the dock and widgets to fit your desktop.
- VI: Sắp xếp dock và widget theo bố cục desktop của bạn.

### B5. Giải trình capability bị hạn chế (`runFullTrust`)

> Lumina Desktop Widgets is a packaged Win32 desktop utility. The app requires `runFullTrust` to create and manage native desktop widget windows and its notification-area icon, discover and launch Windows app shortcuts, and interact with standard Windows media, audio and display controls. It runs in the signed-in user's session. Installation and normal use do not require elevation. Weather uses the separate Windows location capability only after the user chooses Use my location. Approximate coordinates (rounded to two decimal places) for supported areas are sent to MET Norway to fetch the forecast. Users can alternatively select a city manually or leave Weather disabled. The app does not contain code that replaces itself outside the Microsoft Store; updates are delivered only through the Store.

(Câu cuối chỉ giữ nếu đã loại hẳn mã update khỏi bản Store, hoặc đổi thành: "The portable updater present in the source tree is disabled when running as a packaged app.")

### B6. Dữ kiện cho bảng hỏi IARC

- Loại sản phẩm: ứng dụng tiện ích (Utility, Productivity). Chọn đáp án gần nhất.
- Bạo lực, nội dung người lớn, ngôn ngữ thô tục, ma túy, rượu: **không**.
- Cờ bạc mô phỏng hoặc phần thưởng ngẫu nhiên có tiền: **không**. Mua trong ứng dụng là **vật phẩm thẩm mỹ cố định**, không ngẫu nhiên.
- Tương tác người dùng: **không có** chat, bài đăng công khai, chia sẻ giữa tài khoản. Sticky Notes lưu cục bộ, riêng tư.
- Chia sẻ vị trí: **có**, tùy chọn, chỉ khi người dùng chủ động bấm. Gửi tọa độ làm tròn cho MET Norway để lấy dự báo.
- Truy cập Internet: **có** (chỉ MET Norway cho Weather, và Microsoft Store cho add-on).
- Mở chương trình/website bên ngoài do người dùng chọn: có (App Dock).
- Thu thập thông tin cá nhân: không gửi cho nhà phát hành. Không có đăng nhập.
- Kết quả mong đợi: mức thấp nhất (3+/E). Ghi lại certificate ID IARC sau khi cấp.

### B7. Notes for certification

> No app account or purchase is required. From the notification-area icon, open General Settings / Widget Manager. Enable Weather, then use its gear icon to open Weather settings. Select Hanoi or London for a forecast without device location. To test permission, choose Use my location and observe the status under the button. If location is denied, manual city selection remains available. Outside Vietnam and the United Kingdom, device location shows an unsupported-area message. Weather needs Internet access to api.met.no. Start playback in a Windows SMTC-compatible player (e.g. Spotify, Groove, browser media) before testing the Music widget. The app runs in the user session and shows its icon in the notification area; right-click it to open settings or quit. The in-app purchase "Lumina Pro" (General Settings → Lumina Pro) unlocks three optional clock faces; the free app is fully usable without it. The package includes a portable-edition updater that is disabled while running as a packaged app; the Settings screen shows "Updates are managed by Microsoft Store".

### B8. Kết quả kiểm thử đính kèm (nếu hỏi)

- Unit/integration: 286 test đạt (`cargo test --locked`).
- Safe-mode scan: đạt.
- WACK: 0.1.7.0 đạt toàn bộ test bắt buộc. **Cần chạy lại cho 0.1.8.0.**
- Vị trí (0.1.7): cho phép và city thủ công đạt. Từ chối chờ xác nhận.

---

## C. Hồ sơ add-on Lumina Pro

### C1. Thông tin Partner Center

| Trường | Giá trị |
|---|---|
| Add-on thuộc | Lumina Desktop Widgets (9N1538015F2P) |
| Product type | **Durable** (mua một lần, sở hữu vĩnh viễn) |
| Product ID | `lumina_pro` (đúng chữ thường và gạch dưới, vì `store_pro.rs` dùng làm in-app offer token) |
| Store ID add-on | *(ghi lại sau khi tạo, chưa có)* |
| Giá cơ bản | USD 2,99, dùng bảng giá khu vực của Partner Center. Có thể đặt giá Việt Nam thủ công (ví dụ khoảng 59.000 VND) |
| Free trial | Không |
| Sale | Không |
| Markets | Giống app |
| Visibility | Public |
| Content type | "Product" hoặc "Application" (chọn "Product" nếu có) |
| Age rating | Dùng xếp hạng app nếu biểu mẫu cho phép (nội dung thẩm mỹ không ngẫu nhiên) |
| Pricing note | Mua một lần, không subscription, không tự gia hạn |
| Package gắn với add-on | Bản 0.1.8.0 trở lên, nộp **cùng đợt** với app |

### C2. Listing

**English**

- Title: **Lumina Pro**
- Description:

> Unlock three extra clock faces for both desktop clocks: Studio Analog, Neon Flip and Minimal Digital. Lumina Pro is a one-time purchase for Lumina Desktop Widgets. Your free widgets, dock and settings stay free and unchanged.

**Tiếng Việt**

- Tiêu đề: **Lumina Pro**
- Mô tả:

> Mở khóa ba mẫu cho cả hai đồng hồ desktop gồm Studio Analog, Neon Flip và Minimal Digital. Lumina Pro là gói mua một lần dành cho Lumina Desktop Widgets. Các widget, dock và cài đặt miễn phí vẫn giữ nguyên.

**Hình ảnh add-on:** 1 icon 300×300 (có thể dùng icon app hoặc ảnh ba mặt đồng hồ). Ảnh chụp ba mặt Pro thật là tùy chọn nhưng nên có.

### C3. Nội dung được mở khóa

| Mặt đồng hồ | Key trong mã | Áp dụng |
|---|---|---|
| Studio Analog | `studio-analog` | Clock và Clock Two |
| Neon Flip | `neon-flip` | Clock và Clock Two |
| Minimal Digital | `minimal-digital` | Clock và Clock Two |

Cơ chế (đã đối chiếu trong mã):
- Lúc khởi chạy và sau khi mua, app gọi `GetAppLicenseAsync` và tìm add-on có token `lumina_pro` đang `IsActive`.
- Giá hiển thị lấy từ `GetAssociatedStoreProductsByInAppOfferTokenAsync`, nên theo tiền tệ và giá khu vực của Store.
- Chưa sở hữu: chọn mặt Pro bị lọc khỏi danh sách và cấu hình tự quay về mặt miễn phí. Nút "Buy Lumina Pro · <giá>" xuất hiện trong General Settings → Lumina Pro.
- Có nút "Check or restore purchase" để khôi phục quyền sở hữu trên máy mới.
- Hủy giao dịch hoặc không có tài khoản Store: hiện thông báo, các tính năng miễn phí vẫn dùng bình thường.

### C4. Notes for certification (add-on)

> Open General Settings from the notification-area icon and scroll to Lumina Pro. The Buy button shows the Store price and opens the Microsoft Store purchase dialog. After purchase, Studio Analog, Neon Flip and Minimal Digital appear in Clock settings → Face for both clocks. "Check or restore purchase" re-reads the license. Canceling the purchase leaves the free features unchanged. The add-on is a durable, one-time, cosmetic unlock with no randomized content.

### C5. Cần làm trước khi gửi add-on

1. Tạo add-on `lumina_pro` trong Partner Center, ghi Store ID.
2. Cài gói đã liên kết Store, kiểm tra: hiển thị giá đúng khu vực, hộp thoại mua mở, mua thành công mở khóa ngay, khởi động lại vẫn mở khóa, hủy mua không ảnh hưởng, tài khoản không đăng nhập không lỗi, máy mới khôi phục được.
3. Lưu ảnh chụp từng bước làm bằng chứng.

---

## D. Checklist trước khi bấm Submit

### D1. Kỹ thuật
- [ ] Chạy WACK cho MSIX 0.1.8.0 và lưu báo cáo (A2-1)
- [ ] Quyết định xử lý mã `update.rs` trong bản Store (A3-1)
- [ ] Lọc `LICENSES/` chỉ gồm thành phần thực sự đi kèm (A3-5)
- [ ] Rà lại chỉ một gói MSIX được nộp. Hiện có nhiều thư mục `store-*`
- [ ] Xác nhận hash gói nộp là `6145ed82…5e73` hoặc ghi hash mới nếu dựng lại (hash đúng hiện tại: `6145ed82…5e73`)

### D2. Add-on và thanh toán
- [ ] Tạo add-on `lumina_pro`, ghi Store ID (A2-2)
- [ ] Kiểm thử mua/hủy/khôi phục bằng bản liên kết Store (A2-3)

### D3. Pháp lý và hồ sơ
- [ ] Mở URL privacy trên trình duyệt ẩn danh, nội dung khớp `docs/PRIVACY.txt`
- [ ] Mở URL support, có issue tracker hoạt động
- [ ] Thống nhất tên chủ sở hữu bản quyền với MTD Studio (A3-3)
- [ ] Điền IARC và lưu certificate ID (A2-4)
- [ ] Chuẩn bị 4+ ảnh chụp và icon 300×300 (B4)

### D4. Vị trí
- [ ] Chụp trạng thái sau khi Windows từ chối vị trí trên 0.1.8 (A2-5)

### D5. Thứ tự nộp (Partner Center không cho submit add-on trước khi app cha được publish)
1. Add-on `lumina_pro` đã tạo xong (Store ID `9NK5S2V2795N`, 5 mục Complete) → để nháp.
2. Hoàn thiện Store listings và notes của app → Submit app.
3. Khi app đã publish → Submit add-on.
4. Khi add-on live → cài app từ Store, test mua/hủy/khôi phục (C5). Nếu lỗi, sửa trong 0.1.9.
5. Trong khoảng giữa bước 2 và 3, Settings hiện "Microsoft Store could not confirm the add-on" và không có nút Buy. Ghi chú này trong Notes for certification của app.

---

*Tài liệu này dựa trên mã nguồn, manifest, gói MSIX và hồ sơ hiện có tại thời điểm lập. Các bước cần tài khoản Partner Center, WACK và máy thử Store chưa được thực hiện ở đây.*
