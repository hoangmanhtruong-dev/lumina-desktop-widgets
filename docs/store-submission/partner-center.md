# Điền nhanh Microsoft Partner Center

## App chính

Mở **Lumina Desktop Widgets** (Store ID `9N1538015F2P`) và lưu bản nháp theo các mục dưới đây.

| Mục | Giá trị điền |
|---|---|
| Product name | Lumina Desktop Widgets |
| Publisher | MTD Studio |
| Category | Utilities & tools, nếu danh mục này có trong biểu mẫu |
| Base price | Free |
| Markets | Tất cả thị trường khả dụng, theo kết quả phân loại và kiểm duyệt |
| Packages | [MSIX x64 0.1.8.0](../../native-dock/target/store-final-018/LuminaDesktopWidgets-0.1.8-x64.msix) |
| Privacy policy URL | https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html |
| Support URL | https://github.com/mtruongforwork/lumina-desktop-widgets-support |
| Website, nếu cần | https://github.com/mtruongforwork/lumina-desktop-widgets-support |
| English / Vietnamese listing | Copy mô tả ngắn, mô tả đầy đủ và từ khóa từ [hồ sơ app](app.md) |
| Desktop screenshot | [desktop-widgets.png, 1920 × 1080](desktop-widgets.png) |
| Age ratings | Trả lời bảng hỏi IARC dựa trên dữ kiện trong [hồ sơ app](app.md) |
| Restricted capability / Notes for certification | Copy phần `runFullTrust` và hướng dẫn kiểm thử từ [hồ sơ app](app.md) |

Đoạn ngắn để điền khi cần giải thích phạm vi Weather:

> Weather forecasts are available in Vietnam and the United Kingdom. Selecting a city does not require Windows location permission. Device location is optional and is requested only when the user selects Use my location.

## Add-on Lumina Pro

Mở mục **Add-ons** của chính sản phẩm trên. Dùng [mô tả Anh–Việt trong hồ sơ Pro](add-on.md).

| Mục | Giá trị điền |
|---|---|
| Product type | Durable |
| Product ID | `lumina_pro` |
| Display name | Lumina Pro |
| US base price | **USD 2.99** đề xuất, mua một lần |
| Nội dung mở khóa | Studio Analog, Neon Flip và Minimal Digital cho cả hai đồng hồ |
| Age rating | Chọn dùng xếp hạng của app chính nếu biểu mẫu xác nhận add-on mỹ thuật này không cần mức nghiêm ngặt hơn |

Ghi lại **Store ID của add-on** sau khi tạo để đối chiếu lúc kiểm thử.
Product ID `lumina_pro` phải khớp cả chữ thường và dấu gạch dưới vì app dùng
giá trị này để tra giá và quyền mua.

## Trước khi gửi duyệt

- Kết quả WACK hiện có áp dụng cho **0.1.7.0**. Chạy lại với gói **0.1.8.0**.
- Kiểm thử giá khu vực, mở giao diện mua, hủy và khôi phục quyền sở hữu bằng
  bản liên kết với Store. Chuẩn bị ảnh mẫu Pro thật nếu biểu mẫu add-on yêu cầu.
- Bản 0.1.7 đã có bằng chứng cho phép vị trí và chọn Hanoi thủ công. Ghi thêm
  dòng trạng thái ngay khi Windows từ chối và kiểm tra lại trên ứng viên 0.1.8.
