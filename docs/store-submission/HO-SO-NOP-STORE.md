# Hồ sơ nộp Microsoft Store — Lumina Desktop Widgets 1.0.4 + 3 gói add-on Lumina Pro

Ngày cập nhật: 2026-11-27 · Nhà phát hành: MTD Studio · Store ID app: `9N1538015F2P`

Tài liệu gồm 4 phần copy-paste trực tiếp vào Microsoft Partner Center:
(A) Kết quả audit kỹ thuật v1.0.4, (B) Hồ sơ ứng dụng chính, (C) Hướng dẫn tạo & cấu hình đủ 3 gói add-on Lumina Pro trên Partner Center, (D) Checklist trước khi bấm Submit.

---

## A. Kết quả audit v1.0.4 (2026-11-27)

| Hạng mục | Kết quả |
|---|---|
| `cargo test --bin lumen` (native-dock) | **Toàn bộ unit tests PASS, 0 lỗi** |
| `node scripts/check-safe.mjs` | **Đạt** (không PowerShell helper, không `SetWindowsHookEx`, không inject input) |
| `node scripts/test-package-msix.mjs` | **6/6 Đạt** (manifest `1.0.4.0`, đầy đủ assets scale-200/400, staging & MSIX hợp lệ) |
| Gói MSIX nộp Store (sạch, chưa ký) | `native-dock/target/LuminaDesktopWidgets-1.0.4-x64.msix` (`--features store`, không chứa `dev-pro`, không chứa mã tự cập nhật GitHub, kích thước ~4.03 MB) |
| Gói MSIX Sideload test cục bộ | `native-dock/target/LuminaDesktopWidgets-1.0.4-x64-sideload-pro.msix` (chỉ dùng để test cục bộ, **KHÔNG** nộp file này lên Partner Center) |
| Identity / Manifest | `MTDStudio.LuminaDesktopWidgets`, Version `1.0.4.0`, x64, Publisher `CN=F6CFEAEE-C755-4C7E-BDC5-FD89DA169656` |
| Capabilities | `runFullTrust` (xem giải trình B4) và `location` (chỉ dùng cho Weather khi người dùng chủ động bấm "Use my location") |
| Cổng tính năng bản Store | `cfg!(feature = "store")` loại bỏ hoàn toàn `update.rs`; giao diện hiện `"Updates are managed by Microsoft Store"`. `store_pro.rs` dùng `StoreContext` kiểm tra cả 3 token: `lumina_pro_monthly`, `lumina_pro_yearly`, `lumina_pro` |

---

## B. Hồ sơ app (copy-paste vào Partner Center)

### B1. Thông tin sản phẩm
- **Product name:** Lumina Desktop Widgets
- **Publisher display name:** MTD Studio
- **Store ID:** `9N1538015F2P`
- **Package:** `native-dock/target/LuminaDesktopWidgets-1.0.4-x64.msix` (Version `1.0.4.0`, x64, chưa ký — Microsoft tự ký khi xuất bản)
- **Pricing:** Free (có 3 add-on tùy chọn Lumina Pro: Monthly / Yearly / Lifetime)
- **Privacy policy URL:** https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html
- **Support URL:** https://github.com/mtruongforwork/lumina-desktop-widgets-support

### B2. Listing tiếng Anh (en-US)

**Short description:**
> Bring a sleek macOS-inspired desktop experience to Windows: Liquid-Glass Dock, Top Menu Bar, hover Dynamic Island, Music & desktop widgets.

**Description:**
> Transform your Windows desktop with a clean, ultra-smooth, macOS-inspired experience — built in native Rust for 120Hz responsiveness and near-zero idle CPU.
>
> Whether you want a minimalist 4-widget workspace out of the box or a complete Mac-style desktop transformation with a floating Liquid-Glass Dock, Top Menu Bar, and hover-to-expand Dynamic Island, Lumina Desktop Widgets keeps everything fast, sharp, and effortlessly customizable.
>
> MAC-STYLE DESKTOP MODE (OPTIONAL LUMINA PRO)
> • Floating 120Hz Liquid-Glass Dock: Single-row macOS-inspired dock with smooth magnification, smart Auto-hide & Intelli-hide, drag-to-reorder, and Recent Stacks
> • Top Menu Bar: Sleek edge-to-edge top bar with pull-down gestures for Notification Center & Control Center
> • Hover-to-Expand Dynamic Island: Smoothly expands on mouse hover for live music controls, quick timer, and audio adjustments
> • Optional Windows Taskbar Hiding: Clean full-desktop immersion protected by an automatic `--taskbar-guard` safety recovery process
> • Modern Glass Notification Center & Banners (for standard Windows notifications) + draggable 2×2 desktop widget cluster
> • Full Pro Template Library across every widget (7 Music layouts including Vinyl Turntable, Cover Flow, Orbit & Disc; 4 Pomodoro Studio styles; Studio Analog, Neon Flip & Minimal Digital clocks; rich themes for Weather, Calendar, Monitor, Battery & Notes)
> • Saved Personal Layouts & Automatic Monitor Layout Switching
>
> FREE WIDGETS INCLUDED (2 clean starter styles per widget)
> • App Dock with pinned and grouped shortcuts
> • Event-driven Music widget (SMTC) with album art Ambient Glow, per-app volume/mute mixer, multi-session switcher, Shuffle/Repeat & quick YouTube Music search
> • Two independent desktop clocks, calendar, sticky notes, and Pomodoro timer
> • System Monitor (CPU, RAM, disk), Battery monitor & Control Center (audio/display controls)
> • Weather forecasts from MET Norway for Vietnam and the United Kingdom (manual city or optional Windows location)
> • Redesigned Liquid Frosted Glass Settings UI
>
> PRIVACY & NOTICE
> Notes and settings stay locally on your device. No account, no analytics, no ads. Location and notification access are strictly optional and user-initiated.
> Lumina Desktop Widgets is an independent Windows customization app and is not affiliated with or endorsed by Apple Inc.

**What's new in 1.0.4:**
> • Redesigned Liquid Frosted Glass Settings UI with colorful squircle sidebar icons, inset grouped glass containers, and smoother toggles, sliders, and template cards.
> • Dynamic Island now automatically expands smoothly on hover and collapses gracefully when your cursor leaves.
> • Rebuilt Music widget on a zero-idle-CPU event-driven SMTC engine with 7 layouts, album art ambient glow, per-app audio mixer, and quick YouTube Music launcher/search.
> • New Pomodoro Pro studio styles, refined glass Notification Center, smart Dock bottom-edge dwell so maximized app controls are never blocked, and zero-stutter app exit & taskbar toggling.

**Product features (en-US — copy từng dòng vào từng ô Product features trên Partner Center, mỗi dòng < 200 ký tự):**
1. `Mac-style Desktop Mode (Pro): Top Menu Bar, hover-to-expand Dynamic Island & 120Hz single-row Liquid-Glass Dock`
2. `Ultra-lightweight native Rust engine: silky 120Hz animations with near-zero idle CPU and low memory footprint`
3. `Redesigned Liquid Frosted Glass Settings UI with colorful squircle sidebar icons and grouped glass cards`
4. `Event-driven Music widget (SMTC) with 7 layouts, album art Ambient Glow, per-app volume & YouTube Music search`
5. `Smart 120Hz Glass Dock with magnification, Auto-hide, Intelli-hide, drag-to-reorder & Recent Stacks`
6. `Safe optional Windows Taskbar hiding protected by an automatic crash-recovery guard (--taskbar-guard)`
7. `Glass Notification Center & Banners plus pull-down Control Center for quick audio and display adjustments`
8. `Curated Free starter widgets: App Dock, dual Clocks, Calendar, Sticky Notes, Pomodoro, Weather, Battery & System Monitor`
9. `Rich Pro Template Library across all widgets, saved personal layouts & automatic multi-monitor layout switching`
10. `100% local privacy: no account required, no ads, no analytics, and strictly optional location/notification access`

**Search terms:** `desktop widgets`, `app dock`, `dynamic island`, `menu bar`, `music widget`, `glass dock`, `desktop customization`

### B3. Listing tiếng Việt (vi-VN)

**Mô tả ngắn:**
> Trải nghiệm giao diện desktop phong cách Mac ngay trên Windows: Dock kính mờ 120Hz, thanh Menu Bar, Dynamic Island & bộ widget kính mờ native.

**Mô tả:**
> Biến hóa màn hình Windows theo phong cách macOS tối giản, sang trọng và siêu mượt 120Hz — viết hoàn toàn bằng Rust native, tiêu thụ gần như 0% CPU khi nghỉ.
>
> Dù bạn chỉ cần bộ 4 widget kính mờ gọn gàng hay muốn lột xác toàn diện với Thanh Menu Bar trên cùng, Dynamic Island tự phóng to khi rê chuột và Dock kính mờ nổi chuẩn phong cách Mac, Lumina Desktop Widgets đều đáp ứng mượt mà và tùy biến sâu trong giao diện Cài đặt Liquid Frosted Glass mới.
>
> CHẾ ĐỘ DESKTOP PHONG CÁCH MAC (GÓI LUMINA PRO — THÁNG / NĂM / TRỌN ĐỜI)
> • Dock Kính Mờ 120Hz: Thanh Dock 1 hàng phong cách macOS với hiệu ứng phóng to mượt mà, Tự ẩn & Tự ẩn thông minh, kéo thả sắp xếp và Ngăn xếp tệp gần đây
> • Thanh Menu Bar trên cùng: Gọn sắc nét sát mép màn hình, hỗ trợ kéo xuống mở nhanh Trung tâm thông báo & Trung tâm điều khiển
> • Dynamic Island tự mở khi rê chuột: Điều khiển nhạc trực tiếp, hẹn giờ nhanh và chỉnh âm lượng tức thì
> • Tùy chọn ẩn Windows Taskbar an toàn: Tích hợp tiến trình canh gác tự khôi phục (`--taskbar-guard`) khi thoát hoặc gặp sự cố
> • Banner & Trung tâm thông báo kính mờ hiện đại (cho thông báo chuẩn Windows) cùng cụm 4 widget vuông 2×2
> • Trọn bộ mẫu Widget Pro cao cấp cho mọi widget (7 giao diện Music gồm Đĩa than, Cover Flow, Orbit, Disc; 4 mẫu Pomodoro Pro; mặt đồng hồ Studio Analog, Neon Flip, Minimal Digital; mẫu nâng cao cho Thời tiết, Lịch, Pin, Hệ thống, Ghi chú)
> • Lưu bố cục cá nhân & tự động đổi bố cục theo màn hình ngoài
>
> BỘ WIDGET MIỄN PHÍ (kèm 2 mẫu cơ bản gọn đẹp cho mỗi widget)
> • App Dock ghim và nhóm ứng dụng
> • Widget Nhạc (SMTC) theo sự kiện (0% CPU khi nghỉ), ánh sáng nền Ambient Glow theo ảnh bìa, chỉnh âm lượng riêng từng app, chuyển nguồn phát, Shuffle/Repeat và tìm nhanh YouTube Music
> • Hai đồng hồ độc lập, lịch, ghi chú dán và hẹn giờ Pomodoro
> • Giám sát CPU, RAM, ổ đĩa, trạng thái pin và Control Center điều khiển âm thanh/độ sáng
> • Weather dự báo từ MET Norway cho Việt Nam và Vương quốc Anh (chọn thành phố hoặc vị trí Windows tùy chọn)
>
> QUYỀN RIÊNG TƯ & LƯU Ý
> Ghi chú và cài đặt lưu cục bộ trên máy. Không tài khoản, không quảng cáo, không thu thập dữ liệu phân tích.
> Lumina Desktop Widgets là ứng dụng tùy biến Windows độc lập, không liên kết hay đại diện cho Apple Inc.

**Có gì mới trong bản 1.0.4:**
> • Thiết kế lại toàn bộ trang Cài đặt theo phong cách kính mờ Liquid Frosted Glass với thanh điều hướng icon màu, nhóm thẻ bo tròn hiện đại và điều khiển mượt mà.
> • Dynamic Island tự động phóng to mượt 120Hz khi rê chuột vào và tự thu gọn khi rời chuột.
> • Xây dựng lại hoàn toàn widget Nhạc SMTC theo cơ chế sự kiện (0% CPU khi nghỉ) với 7 bố cục, ánh sáng nền theo ảnh bìa, chỉnh âm lượng từng nguồn phát và tìm nhanh YouTube Music.
> • Bổ sung 4 mẫu Pomodoro Pro, làm mới Trung tâm thông báo kính mờ, tối ưu độ trễ chạm cạnh đáy Dock để không che nút của ứng dụng toàn màn hình, và thoát app / ẩn taskbar mượt không giật.

**Tính năng sản phẩm / Product features (vi-VN — copy từng dòng vào từng ô trên Partner Center, mỗi dòng < 200 ký tự):**
1. `Chế độ Desktop phong cách Mac (Pro): Thanh Menu Bar trên cùng, Dynamic Island tự mở khi rê chuột & Dock kính mờ 120Hz`
2. `Engine Rust native siêu nhẹ: chuyển động mượt 120Hz, tiêu thụ gần 0% CPU khi nghỉ và cực ít RAM`
3. `Giao diện Cài đặt Liquid Frosted Glass mới với icon điều hướng đa sắc và các khối kính gom nhóm hiện đại`
4. `Widget Nhạc SMTC theo sự kiện với 7 giao diện, ánh sáng nền theo ảnh bìa, chỉnh âm lượng riêng & tìm YouTube Music`
5. `Dock kính 1 hàng thông minh: phóng to biểu tượng mượt mà, Tự ẩn, Tự ẩn thông minh & Ngăn xếp tệp gần đây`
6. `Tùy chọn ẩn Windows Taskbar an toàn tuyệt đối nhờ tiến trình canh gác tự động khôi phục (--taskbar-guard)`
7. `Trung tâm thông báo & Trung tâm điều khiển kính mờ mở nhanh bằng thao tác kéo từ thanh Menu Bar`
8. `Bộ widget miễn phí gọn đẹp: App Dock, 2 Đồng hồ, Lịch, Ghi chú dán, Pomodoro, Thời tiết, Pin & Giám sát hệ thống`
9. `Kho mẫu Widget Pro cao cấp cho toàn bộ widget, lưu bố cục cá nhân & tự đổi bố cục theo màn hình ngoài`
10. `Quyền riêng tư 100% cục bộ: không cần tài khoản, không quảng cáo, không theo dõi hay thu thập dữ liệu`

**Từ khóa:** `widget Windows`, `dock ứng dụng`, `dynamic island`, `thanh menu bar`, `widget nhạc`, `giao diện desktop`, `tùy biến Windows`

### B4. Giải trình capability bị hạn chế (`runFullTrust` — chuẩn giới hạn `< 500` ký tự của Partner Center: 448 ký tự)
> Native Rust Win32 desktop app requiring runFullTrust to manage layered widget windows, tray icon, user-chosen App Dock shortcuts, standard SMTC/audio/display controls, and optional Desktop Mode (Menu Bar, Dynamic Island, Glass Dock, optional Taskbar hiding with automatic --taskbar-guard recovery; OFF by default). Runs in standard user session without elevation, background services, or self-updater; all updates come strictly via Microsoft Store.

### B5. Notes for certification
> No account or purchase is required to test the core application.
> 1. Launch the app: a clean 4-widget starter layout opens (App Dock, Clock, Calendar, System Monitor). Desktop Mode is OFF by default so the Windows Taskbar remains untouched on first run. Right-click the notification-area icon to open Settings / Widget Manager.
> 2. Free vs Pro templates: Every widget includes 2 free templates available immediately without purchase; Pro templates are clearly badged "PRO" and open the Lumina Pro upgrade page if selected.
> 3. Weather: Enable Weather in Widget Manager, open its gear icon, choose Hanoi or London without location, or click "Use my location" to test location permission.
> 4. Music: Start playback in any Windows SMTC player (YouTube Music in browser, Spotify, Media Player) to test event-driven playback, volume, and session controls.
> 5. Lumina Pro add-ons (`lumina_pro_monthly`, `lumina_pro_yearly`, `lumina_pro`): Visible in Settings → Lumina Pro and Settings → Desktop Mode. Uses `StoreContext` (`GetAppLicenseAsync`, `GetAssociatedStoreProductsByInAppOfferTokenAsync`, `RequestPurchaseByInAppOfferTokenAsync`). Canceling purchase or running offline leaves all free widgets fully functional.
> 6. Desktop Mode (Pro): When enabled by a Pro user, optional Taskbar hiding is protected by a lightweight `--taskbar-guard` process that automatically restores the Windows Taskbar and Desktop icons if the app exits unexpectedly, and can be toggled off at any time in Desktop Mode settings.
> 7. Updates: Managed exclusively by Microsoft Store (`--features store` omits the portable GitHub updater).

---

## C. Hướng dẫn tạo & xuất bản đủ 3 gói add-on Lumina Pro trên Partner Center

Code `store_pro.rs` đã hỗ trợ sẵn cả 3 token. **Quan trọng:** Bạn nên tạo & bấm Submit cả 3 add-on trên Partner Center (hoặc cùng đợt với bản app `1.0.4.0`) để khi người dùng bấm nút mua trên trang Lumina Pro, Microsoft Store trả về đúng giá tiền và mở hộp thoại thanh toán.

### Bảng thông số chính xác (Product ID phải khớp từng ký tự)

| # | Tên hiển thị (Title) | Loại Add-on (Add-on type) | Product ID (Bắt buộc chính xác) | Giá đề xuất (USD) | Chu kỳ & Dùng thử (Trial) |
|---|---|---|---|---|---|
| 1 | **Lumina Pro Monthly** | **Subscription** | `lumina_pro_monthly` | **$2.99 / tháng** | Billing: `1 month` · Free trial: **7 days** (hoặc 3 days) |
| 2 | **Lumina Pro Yearly** | **Subscription** | `lumina_pro_yearly` | **$10.99 / năm** | Billing: `1 year` · Free trial: **7 days** (tiết kiệm ~69%) |
| 3 | **Lumina Pro Lifetime** | **Durable** (Product lifetime: **Forever**) | `lumina_pro` | **$15.99** (1 lần) | Có thể đặt Sale ra mắt `$6.99`–`$9.99` |

### Các bước bấm trên Microsoft Partner Center
1. Vào **Partner Center → Apps and games → Lumina Desktop Widgets → Add-ons → Create a new add-on**.
2. Tạo lần lượt từng add-on thiếu theo bảng trên:
   - Chọn đúng **Add-on type**: `Subscription` (cho Monthly & Yearly) hoặc `Durable` với **Product lifetime = Forever** (cho Lifetime).
   - Nhập chính xác **Product ID** (`lumina_pro_monthly`, `lumina_pro_yearly`, `lumina_pro` — viết thường, dấu gạch dưới).
3. Trong mục **Pricing and availability**:
   - Chọn **Visibility**: `Available in the Store` (hoặc `Available to buy in app` — khuyên chọn **Available in the Store** để người dùng dễ thấy trên trang Store).
   - Chọn mức giá & bật Free Trial (với gói Subscription).
4. Trong mục **Store listings** (thêm `en-US` và `vi-VN`):
   - **Icon add-on (300×300 PNG):** dùng logo Lumina hoặc `packaging/assets/Square150x150Logo.scale-200.png` (đúng kích thước `300×300` PNG!).
   - **English Description:**
     > Unlock Desktop Mode (Top Menu Bar, hover-to-expand Dynamic Island, 120Hz single-row glass Dock, glass Notification Center & Banners, 2×2 widget cluster), the complete Pro template library across all widgets, saved personal layouts, and automatic monitor layout switching.
   - **Vietnamese Description:**
     > Mở khóa Chế độ Desktop (Thanh Menu trên cùng, Dynamic Island tự phóng to khi rê chuột, Dock kính 1 hàng 120Hz, Trung tâm thông báo kính mờ, cụm 4 widget 2×2), trọn bộ mẫu widget Pro cho mọi widget, lưu bố cục cá nhân và tự đổi bố cục theo màn hình.
5. Bấm **Submit to the Store** cho từng add-on trước (hoặc ngay sau khi bấm Submit app `1.0.4.0`).

---

## D. Bộ Logo & Screenshots nộp Partner Center (`store-assets-v1.0.4`)

Toàn bộ file PNG đúng kích thước pixel chuẩn Microsoft Partner Center đã được xuất sẵn trong thư mục `docs/store-submission/store-assets-v1.0.4/`:

### D1. Store Logos (trang Store listings → Store logos)
- **Poster Art `2:3` (khuyên dùng chính):**
  - `720 × 1080`: `docs/store-submission/store-assets-v1.0.4/logos/logo-poster-720x1080.png`
  - `1440 × 2160` (2× sắc nét): `docs/store-submission/store-assets-v1.0.4/logos/logo-poster-1440x2160.png`
- **Box Art / App Tile `1:1`:**
  - `300 × 300`: `docs/store-submission/store-assets-v1.0.4/logos/logo-box-art-300x300.png`
  - `1080 × 1080`: `docs/store-submission/store-assets-v1.0.4/logos/logo-box-art-1080x1080.png`
- **Promotional / Super Hero Art `16:9` (`1920 × 1080`, nếu biểu mẫu mở ô này):**
  - `docs/store-submission/store-assets-v1.0.4/logos/logo-hero-1920x1080.png`
- **Icon riêng cho 3 gói Add-on Lumina Pro (`300 × 300` PNG):**
  - `docs/store-submission/store-assets-v1.0.4/logos/logo-pro-addon-300x300.png`

### D2. Desktop Screenshots (`1920 × 1080` PNG — upload đúng thứ tự 01 → 05 vào ô Desktop Screenshots)
1. **`01-macos-desktop-mode-1920x1080.png`** *(Ảnh bìa hút lượt tải số 1)* — Toàn cảnh Desktop Mode phong cách Mac: Menu Bar, Dynamic Island đang bung điều khiển nhạc, cụm 4 widget 2×2, Music widget Ambient Glow và thanh Dock kính mờ 120Hz.
2. **`02-liquid-glass-settings-1920x1080.png`** — Giao diện Cài đặt mới **Liquid Frosted Glass** (sidebar icon màu + khối kính gom nhóm + thư viện mẫu widget).
3. **`03-music-smtc-and-pomodoro-pro-1920x1080.png`** — Widget Nhạc Đĩa than **Vinyl Pro**, **Pomodoro Chrono Ring & Bento Stats**, Thời tiết và Đồng hồ **Neon Flip**.
4. **`04-notifications-and-control-center-1920x1080.png`** — Trung tâm thông báo & Trung tâm điều khiển kính mờ mở từ thanh Menu Bar.
5. **`05-free-starter-widgets-1920x1080.png`** — Bố cục widget miễn phí gọn đẹp trên Windows 11 (App Dock, Ghi chú dán, Đồng hồ, Lịch, Giám sát hệ thống).

### D3. Checklist cuối trước khi bấm Submit
1. **Packages:** Giữ duy nhất file sạch `native-dock/target/LuminaDesktopWidgets-1.0.4-x64.msix` (xóa gói cũ `0.1.8.0`).
2. **Add-ons:** Tạo & Submit đủ 3 add-on (`lumina_pro_monthly`, `lumina_pro_yearly`, `lumina_pro`) kèm icon `logo-pro-addon-300x300.png`.
3. **Store listings (`en-US` & `vi-VN`):** Dán Description, What's new, **Product features (10 dòng)**, Search terms, và upload bộ **Screenshots (01 → 05)** + **Store logos**.
4. **Submission options / Notes for certification:** Dán giải trình `runFullTrust` (B4) và `Notes for certification` (B5) rồi bấm **Submit to the Store**!
