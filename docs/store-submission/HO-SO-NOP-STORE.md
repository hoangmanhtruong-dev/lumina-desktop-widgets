# Hồ sơ nộp Microsoft Store — Lumina Desktop Widgets 1.0.0 + 3 gói add-on Lumina Pro

Ngày cập nhật: 2026-11-26 · Nhà phát hành: MTD Studio · Store ID app: `9N1538015F2P`

Tài liệu gồm 4 phần copy-paste trực tiếp vào Microsoft Partner Center:
(A) Kết quả audit kỹ thuật v1.0.0, (B) Hồ sơ ứng dụng chính, (C) Hồ sơ 3 gói add-on Lumina Pro, (D) Checklist trước khi bấm Submit.

---

## A. Kết quả audit v1.0.0 (2026-11-26)

| Hạng mục | Kết quả |
|---|---|
| `cargo test --locked` (native-dock) | **332 đạt, 0 lỗi** |
| `node scripts/check-safe.mjs` | **Đạt** (không có PowerShell helper, không `SetWindowsHookEx`, không inject input) |
| `node --test scripts/test-package-msix.mjs` | **Đạt** (manifest `1.0.0.0`, đầy đủ assets scale-200/400, staging & MSIX hợp lệ) |
| Gói MSIX nộp Store (sạch, chưa ký) | `native-dock/target/LuminaDesktopWidgets-1.0.0-x64.msix` (`--features store`, không chứa mã tự cập nhật GitHub, hỗ trợ 3 gói Pro) |
| Gói MSIX Sideload test cục bộ | `native-dock/target/LuminaDesktopWidgets-1.0.0-x64-sideload-pro.msix` (chỉ dùng để test cục bộ, **KHÔNG** nộp file này lên Partner Center) |
| Identity / Manifest | `MTDStudio.LuminaDesktopWidgets`, Version `1.0.0.0`, x64, Publisher `CN=F6CFEAEE-C755-4C7E-BDC5-FD89DA169656` |
| Capabilities | `runFullTrust` (xem giải trình B5) và `location` (chỉ dùng cho Weather khi người dùng chủ động bấm "Use my location") |
| Cổng tính năng bản Store | `cfg!(feature = "store")` loại bỏ hoàn toàn `update.rs`; giao diện hiện `"Updates are managed by Microsoft Store"`. `store_pro.rs` dùng `StoreContext` với token `lumina_pro` |

---

## B. Hồ sơ app (copy-paste vào Partner Center)

### B1. Thông tin sản phẩm
- **Product name:** Lumina Desktop Widgets
- **Publisher display name:** MTD Studio
- **Store ID:** `9N1538015F2P`
- **Package:** `native-dock/target/LuminaDesktopWidgets-0.2.5-x64.msix` (Version `0.2.5.0`, x64)
- **Pricing:** Free (có add-on tùy chọn mua 1 lần `lumina_pro`)
- **Privacy policy URL:** https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html
- **Support URL:** https://github.com/mtruongforwork/lumina-desktop-widgets-support

### B2. Listing tiếng Anh (en-US)

**Short description:**
> Native glass desktop widgets, App Dock, clocks, notes, calendar, Pomodoro, music, system monitor & weather (Vietnam and UK), plus optional Desktop Mode Pro.

**Description:**
> Build a clean, responsive Windows desktop that puts your apps and everyday information within reach. Lumina Desktop Widgets launches with a curated 4-widget starter layout (App Dock, Clock, Calendar, System Monitor) so your desktop stays tidy from day one, and lets you customize opacity, liquid glass blur, and palettes in Settings.
>
> FREE WIDGETS
> • App Dock with pinned and grouped shortcuts
> • Two independent desktop clocks, calendar, sticky notes and Pomodoro timer
> • System Monitor for CPU, memory and disk, plus Battery monitor
> • Control Center for supported Windows audio and display controls
> • Music widget displaying and controlling the active Windows media session (SMTC)
> • Weather forecasts from MET Norway for Vietnam and the United Kingdom (manual city or optional Windows location)
>
> OPTIONAL ONE-TIME PURCHASE — LUMINA PRO
> • Desktop Mode: Top Menu Bar, Dynamic Island (music, quick timer, audio controls), 120Hz single-row glass Dock with smooth Auto-hide & Intelli-hide, optional Taskbar hiding with automatic recovery guard, macOS-style Notification Banners (for standard Windows notifications), and a draggable 2×2 desktop widget cluster
> • Saved Personal Layouts & Automatic Monitor Layout Switching
> • Three extra Pro clock faces: Studio Analog, Neon Flip and Minimal Digital
>
> PRIVACY
> Notes and settings stay locally on your device. No account, no analytics, no ads. Location and notification access are strictly optional and user-initiated.

**What's new in 0.2.5:**
> • New in Lumina Pro: Full Desktop Mode with Top Menu Bar, Dynamic Island, 120Hz single-row glass Dock (Auto-hide, Intelli-hide, drag-to-reorder, Recent Stacks), macOS-style Notification Banners, and 2×2 glass desktop widgets.
> • Cleaner first-run layout: starts with 4 neatly arranged widgets instead of cluttering the screen.
> • Major performance upgrade: asynchronous config saving and shell launching eliminate UI pauses; silky 120Hz Dock auto-hide animation with zero window re-layout stutter.

**Search terms:** `desktop widgets`, `app dock`, `dynamic island`, `clock`, `sticky notes`, `system monitor`, `desktop mode`

### B3. Listing tiếng Việt (vi-VN)

**Mô tả ngắn:**
> Widget kính mờ native, App Dock, đồng hồ, ghi chú, lịch, Pomodoro, nhạc, giám sát hệ thống & thời tiết (VN, Anh), cùng tùy chọn Chế độ Desktop Pro.

**Mô tả:**
> Xây dựng màn hình Windows gọn gàng, mượt mà với các widget kính mờ native và thanh App Dock. Lumina khởi động lần đầu với bố cục gọn gồm 4 widget mặc định (App Dock, Đồng hồ, Lịch, Giám sát hệ thống) và cho phép tùy chỉnh độ mờ kính, bảng màu trong Cài đặt.
>
> WIDGET MIỄN PHÍ
> • App Dock ghim và nhóm ứng dụng
> • Hai đồng hồ độc lập, lịch, ghi chú dán và hẹn giờ Pomodoro
> • Giám sát CPU, RAM, ổ đĩa và trạng thái pin
> • Control Center điều khiển âm thanh, độ sáng màn hình tùy thiết bị
> • Music hiển thị và điều khiển phiên phát nhạc Windows (SMTC)
> • Weather dự báo từ MET Norway cho Việt Nam và Vương quốc Anh (chọn thành phố hoặc vị trí Windows tùy chọn)
>
> GÓI MUA MỘT LẦN TÙY CHỌN — LUMINA PRO
> • Chế độ Desktop: Thanh Menu Bar trên cùng, Dynamic Island (nhạc, hẹn giờ nhanh, âm lượng), Dock kính 1 hàng 120Hz hỗ trợ Tự ẩn & Tự ẩn thông minh siêu mượt, tùy chọn ẩn Taskbar có tiến trình canh gác tự khôi phục an toàn, Banner thông báo kiểu macOS (cho thông báo chuẩn Windows) và cụm 4 widget vuông 2×2
> • Lưu bố cục cá nhân & tự động đổi bố cục theo màn hình ngoài
> • Ba mặt đồng hồ Pro: Studio Analog, Neon Flip và Minimal Digital
>
> QUYỀN RIÊNG TƯ
> Ghi chú và cài đặt lưu cục bộ trên máy. Không tài khoản, không quảng cáo, không thu thập dữ liệu phân tích.

**Có gì mới trong bản 0.2.5:**
> • Mới trong Lumina Pro: Chế độ Desktop với Thanh Menu trên cùng, Dynamic Island, Dock kính 1 hàng 120Hz (Tự ẩn, Tự ẩn thông minh, kéo thả sắp xếp, Ngăn xếp tệp gần đây), Banner thông báo kiểu macOS và cụm 4 widget kính 2×2.
> • Bố cục khởi động lần đầu gọn gàng với 4 widget sắp xếp sẵn.
> • Tối ưu hiệu năng toàn diện: lưu cấu hình & mở ứng dụng bất đồng bộ loại bỏ hiện tượng khựng UI; hiệu ứng trượt thu gọn Dock mượt 120Hz.

**Từ khóa:** `widget Windows`, `dock ứng dụng`, `dynamic island`, `đồng hồ`, `ghi chú`, `giám sát hệ thống`, `chế độ desktop`

### B4. Giải trình capability bị hạn chế (`runFullTrust`)
> Lumina Desktop Widgets is a packaged Win32 desktop utility built in native Rust. `runFullTrust` is required to create and manage native desktop widget windows, the notification-area icon, user-selected shortcut launching in App Dock, standard Windows SMTC/audio/display controls, and the optional Desktop Mode (Menu Bar, Dynamic Island, glass Dock, and optional Windows Taskbar visibility management protected by an automatic recovery guard). The app runs strictly in the signed-in user's session without elevation. Weather uses `location` only when the user clicks "Use my location", sending rounded coordinates to MET Norway. Notification banners in Desktop Mode use the standard WinRT `UserNotificationListener` API only if the user grants Windows Notification Access. The Store build (`--features store`) contains no self-updater; all updates are delivered exclusively via Microsoft Store.

### B5. Notes for certification
> No account or purchase is required to test the core application.
> 1. Launch the app: a clean 4-widget starter layout opens (App Dock, Clock, Calendar, System Monitor). Right-click the notification-area icon to open Settings / Widget Manager.
> 2. Weather: Enable Weather in Widget Manager, open its gear icon, choose Hanoi or London without location, or click "Use my location" to test location permission.
> 3. Music: Start playback in any Windows SMTC player (Spotify, Edge/Chrome media, Media Player) to test controls.
> 4. Lumina Pro add-on (`lumina_pro`): Visible in Settings → Desktop Mode and Settings → Lumina Pro. Uses `StoreContext` (`GetAppLicenseAsync`, `RequestPurchaseByInAppOfferTokenAsync`). Canceling purchase or running offline leaves all free widgets fully functional.
> 5. Desktop Mode (Pro): Optional Taskbar hiding is OFF by default and protected by a lightweight `--taskbar-guard` process that automatically restores the Windows Taskbar and Desktop icons if the app exits unexpectedly.
> 6. Updates: Managed exclusively by Microsoft Store (`--features store` omits the portable GitHub updater).

---

## C. Hồ sơ 3 gói add-on Lumina Pro (Partner Center)

Cả 3 add-on đều mở khóa trọn bộ **Lumina Pro** (`store_pro.rs` tự động kiểm tra quyền sở hữu trên cả 3 token):

| Add-on | Loại trên Partner Center | Product ID (Offer Token) | Giá đề xuất (USD) | Ghi chú khuyến mãi / Trial |
|---|---|---|---|---|
| **Lumina Pro Monthly** | **Subscription** (1 tháng) | `lumina_pro_monthly` | **$2.99 / tháng** | Bật **Free trial 3 ngày hoặc 7 ngày** trực tiếp trên Partner Center |
| **Lumina Pro Yearly** | **Subscription** (1 năm) | `lumina_pro_yearly` | **$10.99 / năm** | ~`$0.92/tháng` (**tiết kiệm 69%** so với gói tháng) |
| **Lumina Pro Lifetime** | **Durable** (mua 1 lần, vĩnh viễn) | `lumina_pro` | **$15.99** (trọn đời) | Có thể chạy **Sale ra mắt Early Bird $6.99 hoặc $9.99** trong 1–3 tháng đầu |

- **English Description (dùng chung, tùy chỉnh câu cuối theo gói):**
  > Unlock Desktop Mode (Top Menu Bar, Dynamic Island, 120Hz single-row glass Dock with Auto-hide & Intelli-hide, macOS-style Notification Banners, and 2×2 glass desktop widgets), saved personal layouts, automatic monitor layout switching, and three Pro clock faces (Studio Analog, Neon Flip, Minimal Digital).
- **Vietnamese Description:**
  > Mở khóa Chế độ Desktop (Thanh Menu trên cùng, Dynamic Island, Dock kính 1 hàng 120Hz hỗ trợ Tự ẩn & Tự ẩn thông minh, Banner thông báo kiểu macOS và cụm 4 widget kính 2×2), lưu bố cục cá nhân, tự đổi bố cục theo màn hình và ba mặt đồng hồ Pro (Studio Analog, Neon Flip, Minimal Digital).

---

## D. Checklist trước khi bấm Submit trên Partner Center
1. Tải lên đúng file sạch: `native-dock/target/LuminaDesktopWidgets-0.2.5-x64.msix` (tuyệt đối **không** up file `-sideload-pro.msix`).
2. (Khuyến nghị) Chạy WACK (`appcert.exe` với quyền Admin) trên bản ký test để kiểm chứng lại lần cuối.
3. Cập nhật 2–4 ảnh chụp màn hình mới (1920×1080 PNG) hiển thị Desktop Mode (Menu Bar + Dynamic Island + Glass Dock + cụm 4 widget) và bố cục 4 widget miễn phí gọn gàng.
4. Dán nội dung phần B & C vào Partner Center và bấm Submit!
