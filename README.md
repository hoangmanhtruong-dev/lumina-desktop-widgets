# Lumina Desktop Widgets

Dock và bộ widget desktop bằng Rust cho Windows 10/11 x64. Dùng **Widget Manager**
để mở, ẩn hoặc ghim widget. Nút bánh răng mở cài đặt của widget, gồm độ trong
suốt, bảng màu và thẻ xem trước mẫu ở các widget hỗ trợ.

## Tính năng

- **App Dock** tìm và mở ứng dụng, nhóm lối tắt và tùy chỉnh bố cục. Có tùy chọn
  phóng to icon, tự ẩn và đặt dock ở bốn cạnh màn hình.
- **Clock và Clock 2** hoạt động độc lập. Các mẫu gồm lật số, ma trận chấm,
  LCD, mặt kim và các mặt đồng hồ khác.
- **Calendar, Sticky Notes và Pomodoro** hiển thị lịch, ghi chú và bộ đếm giờ
  ngay trên desktop.
- **System Monitor và Power Status** hiển thị mức sử dụng CPU, RAM, dung lượng
  đĩa và thông tin nguồn điện.
- **Weather** hiển thị dự báo của MET Norway tại Việt Nam và Vương quốc Anh.
  Widget hỗ trợ tiếng Việt và tiếng Anh. Chọn thành phố trong cài đặt hoặc bấm
  **Dùng vị trí của tôi** để yêu cầu quyền vị trí Windows.
- **Control Center** điều khiển âm lượng, thiết bị âm thanh và màn hình tùy
  khả năng của hệ thống. **Music** điều khiển phiên phát tương thích đang chạy
  qua Windows System Media Transport Controls (SMTC).

Hiệu năng phụ thuộc GPU, DPI, số widget và hiệu ứng đang bật. Bật
**Low-power mode** trong General Settings để giảm hiệu ứng và tần suất hoạt ảnh.
Trong **General Settings → Language**, chọn **English**, **Tiếng Việt** hoặc
theo Windows. Widget Manager và Weather hỗ trợ hai ngôn ngữ này. Một số màn
hình cài đặt chuyên biệt vẫn hiển thị tiếng Anh.

Trong **Widget Manager → Bố cục desktop**, xem trước các mẫu Tập trung, Công việc
và Tối giản. Áp dụng sẽ mở các widget trong mẫu và ẩn các widget còn lại.
**Hoàn tác bố cục** khôi phục trạng thái trước lần áp dụng gần nhất trong phiên
đang chạy. Nội dung ghi chú vẫn được lưu như trước.

Các thao tác giao diện chậm được ghi cục bộ dưới nhãn `ui-health` trong
`logs/lumen.log`. Nhật ký ghi tên thao tác, mã thông điệp Windows và thời gian.

## Phiên bản Microsoft Store

Bản MSIX dự kiến phát hành miễn phí với các tính năng và mẫu của bản 0.1.7.
Add-on **Lumina Pro** là gói mua một lần mở ba mặt đồng hồ và cho phép đặt tên,
lưu tối đa 32 bố cục cá nhân, rồi chuyển qua lại trong **Widget Manager**.
Trong **Tự đổi bố cục theo màn hình · Pro**, chọn riêng mẫu sẵn hoặc bố cục cá nhân khi có màn
hình ngoài và khi rút màn hình ngoài cuối cùng. Mỗi trường hợp có thể tắt
riêng. Lumina chỉ đổi bố cục sau khi Windows xác nhận trạng thái mới. Giá và quyền
sở hữu được lấy từ Microsoft Store. Music
dùng phiên phát của Windows. Mở nhạc trong trình phát hỗ trợ SMTC để Music nhận
bài đang phát. Weather không cần API key. Widget báo rõ khi vị trí nằm ngoài
phạm vi hỗ trợ hoặc không tải được dự báo.

Microsoft Store quản lý cập nhật bản MSIX. Tài nguyên đi cùng gói, còn cấu hình
và log nằm trong `%LOCALAPPDATA%\Packages\<PackageFamilyName>\LocalState`.
Tính năng đồng bộ lối tắt desktop chỉ bật sau khi người dùng chọn trong App Dock
settings trên bản cài mới.

**Trạng thái hiện tại:** gói ứng viên đang kiểm thử. Việc cài trên Windows sạch,
chạy Windows App Certification Kit (WACK) và nộp Store vẫn đang chờ.

## Build và chạy từ mã nguồn

Cần Node.js, Rust MSVC và Visual Studio C++ Build Tools. Từ thư mục dự án:

```powershell
cargo build --release --locked --manifest-path native-dock/Cargo.toml
.\native-dock\target\release\lumen.exe
```

Nếu cần thử tích hợp trình duyệt YouTube Music của bản mã nguồn, build adapter
trước bằng `node scripts/build-native-music.mjs`. Tích hợp này dùng hồ sơ trình
duyệt riêng và thuộc phạm vi kiểm thử của bản mã nguồn hoặc portable.

## Test và đóng gói MSIX

```powershell
npm test
npm run test:music
cargo test --locked --manifest-path native-dock/Cargo.toml -- --test-threads=1
cargo build --release --locked --features store --target-dir native-dock/target/store-build --manifest-path native-dock/Cargo.toml
npm run package:msix
```

Lệnh đóng gói cần Windows SDK có MakeAppx. Kết quả mặc định nằm dưới
`native-dock/target/`. Gói dùng danh tính `MTDStudio.LuminaDesktopWidgets`.
Để sideload và chạy WACK, ký bản kiểm thử bằng chứng chỉ khớp Publisher và dùng
máy kiểm thử đã tin cậy chứng chỉ đó.

## Quyền riêng tư, hỗ trợ và giấy phép

- Xem [thông báo quyền riêng tư công khai của bản Store](https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html)
  hoặc chọn
  **Privacy notice** trong General Settings.
- Mã nguồn gốc Lumen của Nhat Ng phát hành theo [MIT](LICENSE.txt).
  Xem [credits](CREDITS.md) và [thông báo giấy phép bên thứ ba](LICENSES/THIRD-PARTY-NOTICES.md)
  để biết nguồn và điều khoản áp dụng cho thư viện, icon và các tài sản đi kèm.
- Dự báo do [MET Norway](https://api.met.no/) cung cấp theo
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). App tổng hợp dự báo
  theo ngày và chuyển đổi đơn vị để hiển thị. Phạm vi kiểm tra vị trí dùng
  [dữ liệu bản đồ công cộng Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/).
- Báo lỗi tại [GitHub Support](https://github.com/mtruongforwork/lumina-desktop-widgets-support).
  Kiểm tra log trước khi chia sẻ và loại bỏ thông tin cá nhân.
