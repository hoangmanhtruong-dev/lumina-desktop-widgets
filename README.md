# LuminaDock: Fluid Glass & Desktop Widgets for Windows 11

<p align="center">
  <strong>Bộ Dock và Tiện Ích Desktop Kính Mờ (Liquid Glass) Siêu Mượt 120Hz Bằng Native Rust</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-0078D4?logo=windows" alt="Platform">
  <img src="https://img.shields.io/badge/Language-Rust%20100%25-orange?logo=rust" alt="Language">
  <img src="https://img.shields.io/badge/Frame%20Rate-120Hz%20VSync-brightgreen" alt="120Hz">
  <img src="https://img.shields.io/badge/Store%20Ready-MSIX%20Package-blue?logo=windowsstore" alt="MSIX">
  <img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License">
</p>

---

## 🌟 Giới Thiệu

**LuminaDock** là ứng dụng tùy biến giao diện desktop cao cấp dành cho Windows 10/11 x64, mang phong cách Dock kính mờ (Liquid Glass) hiện đại của macOS lên hệ điều hành Windows với hiệu năng tối ưu tuyệt đối:

* **100% Native Rust & Win32 Direct Composition:** Không sử dụng Electron, không WebViews, không ngốn tài nguyên. Khởi động tức thì (< 500ms) và chiếm dụng RAM cực thấp (< 90MB).
* **Chuẩn chuyển động 120Hz VSync:** Mọi hiệu ứng lướt chuột, phóng to icon và lật đĩa nhạc đều được đồng bộ khung hình mượt mà ở tần số quét cao (8.33 ms/khung hình).
* **Đóng gói chuẩn Microsoft Store (MSIX):** Sẵn sàng để phát hành lên Microsoft Store với đầy đủ hệ thống cấp phép bản quyền (Free & Pro Tier) và cài đặt/gỡ cài đặt sạch sẽ chỉ với 1 cú click.

---

## 🚀 Tính Năng Nổi Bật

### 1. Thanh Dock Thông Minh & Hiệu Ứng Phóng To 120Hz (Dock Magnification)
* **2 Chế độ sóng phóng to:** Hỗ trợ cả **Parabolic** (sóng parabol nhọn, tập trung) và **Gaussian** (sóng tỏa mềm tự nhiên) khi lướt chuột qua các biểu tượng.
* **Thuật toán đẩy lân cận $C^1$-Smooth:** Tự động điều chỉnh khoảng cách các icon xung quanh, triệt tiêu hoàn toàn hiện tượng chồng lấn hoặc va chạm hình ảnh.
* **Auto-Hide & Intelli-Hide:** Tự động trượt ẩn khi cửa sổ làm việc chạm tới và trượt ra êm ái khi rê chuột vào thanh peek bar 4px ở mép màn hình. Nhận diện thông minh không bao giờ ẩn nhầm khi click vào màn hình nền (Desktop) hoặc Taskbar.
* **Tùy biến 4 cạnh màn hình:** Đặt Dock ở **Bottom (Dưới)**, **Top (Trên)**, **Left (Trái)** hoặc **Right (Phải)** với trục nâng icon và kích thước tự động xoay ngang/dọc thích ứng.

### 2. Bảng Cài Đặt Glass UI & Xem Trước Tức Thì (Live Preview)
* **Thanh trượt trực quan:** Tự do điều chỉnh kích thước icon, bán kính Blur, độ nhám sương (Frost Strength), độ trong suốt (Opacity) và màu kính (Tint).
* **Live Preview 100%:** Mọi thay đổi phản hồi tức thì lên màn hình desktop ngay trong thời gian thực mà không cần khởi động lại ứng dụng.
* **Đồng bộ màu Windows 11:** Tự động bắt màu Accent Color từ DWM Registry của Windows 11 hoặc cá nhân hóa qua bảng chọn màu riêng.

### 3. Trình Phát Nhạc 3D Coverflow Mini-Player
* **Hỗ trợ Universal Windows Media (WinRT SMTC) & Spotify:** Kết nối và điều khiển trực tiếp **Spotify Desktop**, **VLC**, **Windows Media Player**, YouTube Music, Chrome, Edge,...
* **Đĩa than xoay 3D Coverflow:** Đồng bộ ảnh bìa Album, tên bài hát, nghệ sĩ và thanh tua nhạc chống nhảy vị trí (Seek debounce).
* **Chuyển nguồn 1-click:** Nút chuyển đổi nhanh giữa Spotify / Universal SMTC và YouTube Music.

### 4. Hệ Thống Tiện Ích Đa Dạng (10+ Desktop Widgets Suite)
* **System Resource Monitor (sysmon):** Theo dõi CPU, RAM, và Ổ đĩa C: thời gian thực với biểu đồ sóng Sparkline mượt mà 120Hz.
* **Weather & Forecast (weather):** Dự báo thời tiết 3 ngày, nhiệt độ, độ ẩm, gió và chuyển đổi tức thì giữa °C và °F.
* **Focus & Pomodoro Timer (pomodoro):** Bộ đếm thời gian tập trung 25/5 chuẩn Pomodoro, chuông báo hoàn thành và huy hiệu kỷ lục ngày.
* **Battery & Power Hub (battery):** Viên pin 3D hiệu ứng kính lỏng với đèn sạc nhanh, ước tính thời lượng pin còn lại và thời gian chạy máy (System Uptime).
* **System Control Center (controls):** Bảng điều khiển âm lượng phản hồi 0ms siêu tốc (Fast-Path COM) cùng bộ đệm Backdrop Blit Caching triệt tiêu giật lag.
* **Universal Media (music):** Trình phát nhạc đĩa than 3D Coverflow đồng bộ Spotify & WinRT SMTC.
* **Clock & Calendar:** Đồng hồ và lịch đa giao diện, tối giản và tinh tế.
* **Sticky Notes:** Ghi chú nhanh trên nền kính mờ với bộ typography chuyên dụng.

---

## 📥 Cài Đặt & Sử Dụng

### Cách 1: Cài đặt chính thức qua gói MSIX (Khuyên dùng)
Gói cài đặt chuẩn Windows Store đã được đóng gói sẵn trong thư mục `packaging/`:
1. Vào thư mục `packaging/`.
2. Nháy đúp vào tệp **`LuminaDock-0.1.6-x64.msix`**.
3. Bấm **Install** trong cửa sổ cài đặt của Windows. Ứng dụng sẽ xuất hiện ngay trong menu Start.

### Cách 2: Chạy trực tiếp (Portable / Development)
* **Từ File Explorer:** Nháy đúp vào tệp **`run.cmd`** hoặc **`Launch Lumen.pyw`** ở thư mục gốc.
* **Từ PowerShell:**
  ```powershell
  cd "D:\Go-Live\MS\Widget Windows 2\Lumen"
  # Bật cờ trải nghiệm đầy đủ tính năng Pro:
  $env:LUMINA_DEV_PRO=1
  .\native-dock\target\release\lumen.exe
  ```

> **Mẹo:** Khi app khởi chạy, hãy nhấn tổ hợp phím **`Windows + D`** (hoặc thu nhỏ các cửa sổ khác) để ngắm nhìn thanh Dock trên màn hình nền. Nhấp vào nút **`···`** trên Dock để mở bảng Cài đặt.

---

## 🛠️ Biên Dịch Từ Mã Nguồn (Build From Source)

### Yêu Cầu Môi Trường
* **Hệ điều hành:** Windows 10/11 x64.
* **Công cụ:** Node.js (v18+), Rust MSVC toolchain (`cargo`), Visual Studio C++ Build Tools.

### Các Bước Biên Dịch
```bash
# 1. Cài đặt các gói công cụ build
npm ci

# 2. Kiểm tra quy chuẩn mã nguồn an toàn
node scripts/check-safe.mjs

# 3. Biên dịch module cầu nối Music Bridge
node scripts/build-native-music.mjs

# 4. Biên dịch bản Release tối ưu hóa cao nhất (LTO)
cargo build --release --locked --manifest-path native-dock/Cargo.toml

# 5. Đóng gói MSIX cho Microsoft Store
npm run package:msix
```

### Chạy Kiểm Thử (Automated Tests)
```bash
# Chạy toàn bộ 279 bài kiểm thử đơn vị & tích hợp của Rust:
cargo test --locked --manifest-path native-dock/Cargo.toml

# Chạy kiểm thử đóng gói MSIX và kiểm tra an toàn:
npm test
```

---

## 💼 Mô Hình Thương Mại Hóa (Microsoft Store Monetization)

LuminaDock được thiết kế theo mô hình **Freemium** tối ưu cho Microsoft Store:

| Phiên Bản | Giá Bán | Quyền Lợi & Tính Năng |
| :--- | :--- | :--- |
| **Bản Miễn Phí (Free)** | **$0** | Thanh Dock tiêu chuẩn, Đồng hồ (Clock), Lịch (Calendar), hiệu ứng Glass mặc định. |
| **Bản Lumina Pro** | **$4.99** *(Trọn đời)* | Mở khóa Dock Magnification 120Hz, Auto-Hide & 4 cạnh màn hình, Spotify/YouTube Coverflow Music player, Control Center, Sticky Notes, tùy biến Glass Tint. |

*Tích hợp sẵn giao thức gọi mua hàng 1-click qua Microsoft Store (`ms-windows-store://`) cùng cơ chế xác thực offline license tại `config/license.json`.*

---

## 📄 Bản Quyền & Tham Khảo Bên Thứ Ba (Credits & Attribution)

Dự án này được phát triển, tùy biến và duy trì bởi đội ngũ **LuminaDock**.

### Tham khảo & Tri ân (Third-Party Reference)
* Dự án này được kế thừa, mở rộng và tham khảo trực tiếp từ mã nguồn nền tảng gốc **Lumen** được tạo bởi tác giả **Nhat Ng** (phát hành dưới giấy phép mã nguồn mở [MIT License](LICENSE.txt)).
* Chúng tôi xin chân thành cảm ơn **Nhat Ng** vì những đóng góp nghiên cứu ban đầu xuất sắc về Win32 Direct Composition, DWM blur shaders và kiến trúc giao diện native nhẹ nhàng trên Windows.
* Đồng thời xin gửi lời tri ân đến các cộng đồng mã nguồn mở phía sau: *Rust, windows-rs, resvg, tiny-skia, Serde, Vite, Node.js, Koffi, Lucide, Feather* và toàn bộ các thư viện liên quan.

Xem chi tiết danh mục bản quyền tại [CREDITS.md](CREDITS.md) và [LICENSES/THIRD-PARTY-NOTICES.md](LICENSES/THIRD-PARTY-NOTICES.md).

Mã nguồn dự án tuân thủ đầy đủ các điều khoản của giấy phép [MIT License](LICENSE.txt).
