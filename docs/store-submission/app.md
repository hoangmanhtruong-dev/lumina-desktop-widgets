# Lumina Desktop Widgets · Microsoft Store submission

| Partner Center field | Proposed value |
|---|---|
| Product | Lumina Desktop Widgets |
| Publisher | MTD Studio |
| Store ID | 9N1538015F2P |
| Identity name | MTDStudio.LuminaDesktopWidgets |
| Publisher ID in manifest | CN=F6CFEAEE-C755-4C7E-BDC5-FD89DA169656 |
| Package | [LuminaDesktopWidgets-0.1.8-x64.msix](../../native-dock/target/store-final-018/LuminaDesktopWidgets-0.1.8-x64.msix) |
| Package version | 0.1.8.0 |
| Pricing | Free with optional one-time Lumina Pro add-on |
| Markets | All available markets, subject to age rating and certification |
| Category | Utilities & tools, or the closest available desktop customization category |
| Listings | English and Vietnamese |
| Privacy policy URL | https://mtruongforwork.github.io/lumina-desktop-widgets-support/privacy.html |
| Support URL / Support contact | https://github.com/mtruongforwork/lumina-desktop-widgets-support |

## English listing

**Short description**

Customize your Windows desktop with an app dock and adjustable widgets for time, notes, weather, music controls and system information.

**Description**

Build a desktop that puts your apps and everyday information within reach. Pin and group shortcuts in App Dock, arrange widgets to fit your layout, and adjust palettes and opacity. Widget Manager lets you enable the widgets you want.

Use two independent clocks, a calendar, sticky notes and a Pomodoro timer. Watch CPU, memory, disk and battery information. Control Center brings supported Windows sound and display controls to your desktop. Music shows and controls an active Windows media session from a compatible player.

Weather shows forecasts from MET Norway for **Vietnam and the United Kingdom**. Choose a city or optionally use Windows location. Weather and Widget Manager are available in English and Vietnamese. Some specialist settings currently appear in English.

The optional Lumina Pro purchase adds Studio Analog, Neon Flip and Minimal Digital clock faces.

**Search terms:** desktop widgets, app dock, clock, Pomodoro, sticky notes, weather, system monitor

## Danh mục tiếng Việt

**Mô tả ngắn**

Tùy biến màn hình Windows với dock ứng dụng và widget đồng hồ, ghi chú, thời tiết, điều khiển nhạc và thông tin hệ thống.

**Mô tả**

Ghim và nhóm lối tắt trong App Dock, sắp xếp các widget trên desktop và chỉnh bảng màu, độ trong suốt. Dùng Widget Manager để bật các widget bạn cần.

Dùng hai đồng hồ độc lập, lịch, ghi chú và bộ hẹn giờ Pomodoro. Theo dõi CPU, RAM, dung lượng đĩa và pin. Control Center hỗ trợ các điều khiển âm thanh và màn hình tùy thiết bị. Music hiển thị và điều khiển phiên phát Windows đang hoạt động từ trình phát tương thích.

Weather cung cấp dự báo từ MET Norway cho **Việt Nam và Vương quốc Anh**. Bạn có thể chọn thành phố hoặc chủ động dùng vị trí Windows. Weather và Widget Manager có tiếng Anh và tiếng Việt. Một số màn hình cài đặt chuyên biệt hiện dùng tiếng Anh.

Gói mua một lần Lumina Pro bổ sung ba mặt đồng hồ Studio Analog, Neon Flip và Minimal Digital.

**Từ khóa:** widget Windows, dock ứng dụng, đồng hồ, Pomodoro, ghi chú, thời tiết, giám sát hệ thống

## Screenshots

Use [desktop-widgets.png](desktop-widgets.png) for the desktop listing. It shows the dock with Clock, Weather, Calendar, Pomodoro, system monitoring and power widgets. Suggested captions:

- English: Arrange the dock and widgets to fit your desktop.
- Tiếng Việt: Sắp xếp dock và widget theo bố cục desktop của bạn.

Additional captures should show Widget Manager, clock templates and the Weather settings feedback in isolation. Use sample notes and media, and exclude accounts, chat windows and personal files.

## Restricted capability explanation

> Lumina Desktop Widgets is a packaged Win32 desktop utility. The app requires `runFullTrust` to create and manage native desktop widget windows and its notification-area icon, discover and launch Windows app shortcuts, and interact with standard Windows media, audio and display controls. It runs in the signed-in user's session. Installation and normal use do not require elevation. Weather uses the separate Windows location capability only after the user chooses Use my location. Approximate coordinates for supported areas are sent to MET Norway to fetch the forecast. Users can alternatively select a city manually or leave Weather disabled.

## IARC facts for the questionnaire

- Product type is a desktop utility. Select the closest matching option offered by the questionnaire.
- The app supplies no games, simulated gambling or monetized randomized rewards. It offers an optional non-random cosmetic in-app purchase through Microsoft Store.
- Sticky Notes stores private user-authored text locally. The app provides no in-app chat, public user posts, social sharing or exchange of notes between accounts.
- App Dock opens user-selected external programs. Music displays metadata and artwork from a media session the user started in a compatible external player. Weather uses MET Norway and optionally accesses device location. Disclose these behaviors if the questionnaire asks about external content or location.
- Fill in the exact Partner Center questions based on the candidate build. IARC generates the ratings. A rating or certificate ID has not yet been issued for this draft.

## Notes for certification

> No app account or purchase is required. From the notification area, open General Settings / Widget Manager. Enable Weather, then use its gear icon to open Weather settings. Select Hanoi or London for a forecast without device location. To test permission, choose Use my location and observe the status under the button. If location is denied, the manual city selection remains available. If outside Vietnam or the United Kingdom, device location shows an unsupported-area message. Start playback in a Windows SMTC-compatible player before testing the Music widget.

WACK completed against the signed 0.1.7.0 MSIX after resetting the kit. All
mandatory tests passed. The optional Blocked executables test flagged imports
of `CreateProcessW`, `ShellExecuteW` and `ShellExecuteExW`. User-initiated app
and shortcut launching is core to App Dock. Review which imports remain
necessary for the Store build before certification. See the
[location test results](location-check.md). The allowed-location branch passed
on the installed package, and the manual Hanoi fallback displayed a forecast.
The status immediately after Windows denies location still needs confirmation.
That WACK result applies only to 0.1.7.0. Run WACK on the new candidate and
complete purchase and restore tests before submitting the 0.1.8.0 app and add-on.
This file is a local submission draft.
