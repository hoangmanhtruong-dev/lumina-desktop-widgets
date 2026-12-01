<div align="center">

<img src="docs/store-submission/store-assets-v1.0.4/logos/logo-box-art-300x300.png" width="128" alt="Lumina Desktop Widgets logo">

# Lumina Desktop Widgets

**Dock kính mờ, Menu Bar, Dynamic Island và bộ widget desktop native Rust cho Windows 10/11.**
<br>
*A native Rust, macOS‑inspired dock and desktop widget suite for Windows 10/11 x64.*

[![Release](https://img.shields.io/github/v/release/hoangmanhtruong-dev/lumina-desktop-widgets?label=release)](https://github.com/hoangmanhtruong-dev/lumina-desktop-widgets/releases/latest)
[![Build](https://github.com/hoangmanhtruong-dev/lumina-desktop-widgets/actions/workflows/portable.yml/badge.svg)](https://github.com/hoangmanhtruong-dev/lumina-desktop-widgets/actions/workflows/portable.yml)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4)
![Rust](https://img.shields.io/badge/built%20with-Rust-B7410E)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE.txt)

</div>

![Mac-style Desktop Mode](docs/store-submission/store-assets-v1.0.4/screenshots/01-macos-desktop-mode-1920x1080.png)

## Giới thiệu

Lumina Desktop Widgets biến desktop Windows thành không gian làm việc gọn gàng,
mượt 120Hz theo phong cách macOS. Toàn bộ giao diện chạy trong một host Rust
native — không Electron, không WebView — nên gần như không tốn CPU khi nghỉ.

Dùng **Widget Manager** để mở, ẩn hoặc ghim widget. Nút bánh răng mở cài đặt
riêng của từng widget: độ trong suốt, bảng màu và thẻ xem trước mẫu.

## Tính năng

### Bộ widget miễn phí

| Widget | Mô tả |
|---|---|
| **App Dock** | Tìm và mở ứng dụng, nhóm lối tắt, phóng to icon, tự ẩn, đặt ở bốn cạnh màn hình |
| **Music** | Widget nhạc theo sự kiện qua Windows SMTC, ánh sáng nền theo ảnh bìa, chỉnh âm lượng từng app, chuyển nguồn phát, Shuffle/Repeat, tìm nhanh YouTube Music |
| **Clock & Clock 2** | Hai đồng hồ độc lập: lật số, ma trận chấm, LCD, mặt kim… |
| **Calendar, Sticky Notes, Pomodoro** | Lịch, ghi chú và bộ đếm giờ ngay trên desktop |
| **System Monitor & Battery** | CPU, RAM, dung lượng đĩa và trạng thái nguồn |
| **Control Center** | Âm lượng, thiết bị âm thanh và độ sáng màn hình |
| **Weather** | Dự báo MET Norway cho Việt Nam và Vương quốc Anh, không cần API key |

### Lumina Pro (add-on Microsoft Store)

- **Mac-style Desktop Mode**: Top Menu Bar, Dynamic Island tự mở khi rê chuột,
  Dock kính mờ 1 hàng 120Hz có magnification, Auto-hide/Intelli-hide, kéo thả
  sắp xếp và Recent Stacks.
- **Ẩn Windows Taskbar an toàn**, có tiến trình canh gác `--taskbar-guard` tự
  khôi phục khi thoát hoặc gặp sự cố.
- **Notification Center & banner kính mờ**, cụm widget 2×2.
- **Thư viện mẫu Pro**: 7 bố cục Music (Vinyl, Cover Flow, Orbit, Disc…),
  4 mẫu Pomodoro Studio, đồng hồ Studio Analog / Neon Flip / Minimal Digital.
- **Bố cục cá nhân** (tối đa 32) và **tự đổi bố cục khi cắm/rút màn hình ngoài**.

Gói Pro có ba lựa chọn: theo tháng, theo năm hoặc trọn đời. Giá và quyền sở hữu
lấy trực tiếp từ Microsoft Store.

<table>
<tr>
<td><img src="docs/store-submission/store-assets-v1.0.4/screenshots/02-liquid-glass-settings-1920x1080.png" alt="Liquid Glass Settings"></td>
<td><img src="docs/store-submission/store-assets-v1.0.4/screenshots/03-music-smtc-and-pomodoro-pro-1920x1080.png" alt="Music và Pomodoro"></td>
</tr>
<tr>
<td><img src="docs/store-submission/store-assets-v1.0.4/screenshots/04-notifications-and-control-center-1920x1080.png" alt="Notification Center và Control Center"></td>
<td><img src="docs/store-submission/store-assets-v1.0.4/screenshots/05-free-starter-widgets-1920x1080.png" alt="Widget miễn phí"></td>
</tr>
</table>

## Cài đặt

| Kênh | Cách cài | Cập nhật |
|---|---|---|
| **Microsoft Store** (khuyên dùng) | Tìm *Lumina Desktop Widgets* (Store ID `9N1538015F2P`) | Store tự quản lý |
| **Portable ZIP** | Tải `Lumen-<version>-windows-x86_64.zip` ở [Releases](https://github.com/hoangmanhtruong-dev/lumina-desktop-widgets/releases/latest), giải nén vào thư mục có quyền ghi, chạy `Lumen.exe` | General Settings → Updates |

Bản portable không cần cài Python, Node, Rust hay Visual Studio. Đây là bản
chưa ký số, nên Windows SmartScreen có thể cảnh báo ở lần chạy đầu.

**Yêu cầu:** Windows 10/11 x64. Chưa có bản ARM64 hoặc 32-bit.

## Mẹo sử dụng

- **General Settings → Language**: English, Tiếng Việt hoặc theo Windows.
- **Low-power mode** giảm hiệu ứng và tần suất hoạt ảnh trên máy yếu.
- **Widget Manager → Bố cục desktop**: xem trước và áp dụng các mẫu Tập trung,
  Công việc, Tối giản. **Hoàn tác bố cục** khôi phục trạng thái trước đó trong
  phiên đang chạy.
- Music nhận bài đang phát từ mọi trình phát hỗ trợ SMTC (Spotify, trình duyệt,
  Media Player…).

## Build từ mã nguồn

Cần Node.js, Rust (MSVC toolchain) và Visual Studio C++ Build Tools.

```powershell
npm ci
cargo build --release --locked --manifest-path native-dock/Cargo.toml
.\native-dock\target\release\lumen.exe
```

Tích hợp trình duyệt YouTube Music (tùy chọn): build adapter trước bằng
`node scripts/build-native-music.mjs`.

### Test

```powershell
npm test
npm run test:music
cargo test --locked --manifest-path native-dock/Cargo.toml -- --test-threads=1
```

### Đóng gói MSIX (bản Store)

```powershell
cargo build --release --locked --features store --target-dir native-dock/target/store-build --manifest-path native-dock/Cargo.toml
npm run package:msix
```

Cần Windows SDK có MakeAppx. Gói dùng danh tính `MTDStudio.LuminaDesktopWidgets`.
Để sideload và chạy WACK, ký bằng chứng chỉ khớp Publisher trên máy đã tin cậy
chứng chỉ đó.

### Phát hành portable

Đẩy tag `v<version>` (khớp `native-dock/Cargo.toml`). Workflow
[portable.yml](.github/workflows/portable.yml) chạy test, build ZIP portable,
kiểm tra và tạo GitHub Release với nội dung từ
[docs/release-notes.md](docs/release-notes.md).

## Cấu trúc thư mục

```
native-dock/     Host Rust: dock, Desktop Mode, Settings UI, Store/Pro
widgets/         Mã nguồn từng widget (music, clock, weather, pomodoro, …)
scripts/         Build, đóng gói MSIX/portable, kiểm tra an toàn
packaging/       AppxManifest và tài nguyên MSIX
docs/            Release notes, hướng dẫn, hồ sơ nộp Store
LICENSES/        Giấy phép bên thứ ba
```

## Quyền riêng tư

Không cần tài khoản, không quảng cáo, không analytics. Quyền vị trí và thông
báo đều là tùy chọn. Xem
[thông báo quyền riêng tư](https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html)
hoặc **Privacy notice** trong General Settings.

Log cục bộ nằm ở `logs/lumen.log` (bản portable) hoặc
`%LOCALAPPDATA%\Packages\<PackageFamilyName>\LocalState` (bản Store). Hãy xóa
thông tin cá nhân trước khi chia sẻ log.

## Hỗ trợ

Báo lỗi và góp ý tại
[lumina-desktop-widgets-support](https://github.com/mtruongforwork/lumina-desktop-widgets-support).

## Giấy phép và ghi công

- Phát hành theo [MIT License](LICENSE.txt). Dựa trên mã nguồn gốc Lumen của
  Nhat Ng; phần chỉnh sửa © 2026 MTD Studio.
- Xem [CREDITS](CREDITS.md) và
  [thông báo giấy phép bên thứ ba](LICENSES/THIRD-PARTY-NOTICES.md) cho thư
  viện, icon và tài sản đi kèm.
- Dự báo thời tiết do [MET Norway](https://api.met.no/) cung cấp theo
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Ranh giới vị trí
  dùng dữ liệu [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/).

Lumina Desktop Widgets là ứng dụng độc lập, không liên kết hay được Apple Inc.
bảo trợ.
