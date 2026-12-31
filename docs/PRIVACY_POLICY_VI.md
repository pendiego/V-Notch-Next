# Chính Sách Bảo Mật - V-Notch Next

**Ngày hiệu lực:** 31 tháng 12, 2026

**Phạm vi:** cây mã nguồn hiện tại của V-Notch Next (phiên bản 0.2.3 cùng các thay đổi về sau trong kho mã). Tính năng khả dụng phụ thuộc vào bản bạn đã cài đặt.

**Người duy trì:** pendiego  
**Liên hệ:** [github.com/pendiego/V-Notch-Next/issues](https://github.com/pendiego/V-Notch-Next/issues) (công khai; không đăng bí mật hoặc dữ liệu cá nhân tại đó)

**Ngôn ngữ:** [English](PRIVACY_POLICY.md) · Tiếng Việt · [Português (Brasil)](PRIVACY_POLICY_PT.md)

**Lưu ý:** Nếu bản dịch này khác với bản tiếng Anh, bản tiếng Anh là bản chính thức và được ưu tiên áp dụng.

---

## 1. Giới thiệu

V-Notch Next là ứng dụng máy tính để bàn miễn phí, mã nguồn mở (Apache-2.0) dành cho Windows. Ứng dụng tái tạo lớp phủ kiểu notch / Dynamic Island, hiển thị nội dung đang phát, trạng thái pin và Bluetooth, lịch sử clipboard, lịch, ghi chú và lời nhắc, bộ hẹn giờ, bộ trộn âm thanh, bộ theo dõi hệ thống, công cụ chụp màn hình, trình khởi chạy kiểu Spotlight và các thông tin môi trường khác. Đây là ứng dụng Rust và Slint, phát triển từ [V-Notch](https://github.com/w0otdev/V-Notch) của w0otdev và các cộng tác viên, cũng theo giấy phép Apache-2.0. Các tác giả gốc được ghi nhận là nguồn gốc của dự án; họ không duy trì hay vận hành V-Notch Next.

Chính sách này giải thích ứng dụng đọc những dữ liệu nào, dữ liệu đi đâu, được lưu những gì và bạn kiểm soát chúng ra sao. Chính sách mô tả hành vi của mã nguồn công khai tại [github.com/pendiego/V-Notch-Next](https://github.com/pendiego/V-Notch-Next).

**Nguyên tắc cốt lõi:** V-Notch Next ưu tiên xử lý cục bộ. Ứng dụng không có phân tích, không có telemetry, không có quảng cáo, không có mã định danh theo dõi, không tải lên nhật ký hay báo cáo lỗi và không có cấu hình từ xa. Ứng dụng không cần tài khoản và người duy trì không vận hành máy chủ backend nào. Ứng dụng chỉ gửi yêu cầu mạng cho các tính năng cụ thể nêu ở mục 2, và phần lớn đều tắt theo mặc định hoặc chỉ chạy khi bạn yêu cầu.

Tài liệu này mô tả cách thực hành của chính ứng dụng. Tài liệu không cam kết rằng các dịch vụ bên thứ ba, thành phần của hệ điều hành hoặc các bản dựng đã chỉnh sửa không thu thập dữ liệu. Các bên thứ ba nhận yêu cầu (ví dụ GitHub hoặc nhà cung cấp lời bài hát) luôn thấy địa chỉ IP công khai của bạn cùng siêu dữ liệu kết nối thông thường, và áp dụng chính sách riêng của họ.

Các thuật ngữ dùng ở đây:

- **Cục bộ**: được xử lý trên máy tính của bạn và tính năng đó không gửi đi đâu.
- **Tạm thời**: chỉ giữ trong bộ nhớ khi cần, không bao giờ ghi ra đĩa.
- **Mặc định**: giá trị của cài đặt đối với bản cài mới. Tệp cài đặt đã tồn tại giữ nguyên giá trị đã lưu trong đó.

---

## 2. Các điểm đến mạng tóm tắt

V-Notch Next dùng trình khách HTTP riêng (TLS SChannel của Windows, tuân theo proxy hệ thống). Mọi điểm đến mà ứng dụng liên hệ đều có trong bảng này. "Chế độ chỉ cục bộ" được mô tả ở mục 9.

| Điểm đến | Tính năng | Dữ liệu gửi đi (ngoài địa chỉ IP của bạn) | Mặc định | Kiểm soát |
|---|---|---|---|---|
| `github.com`, `api.github.com` (+ `objects.githubusercontent.com`, `release-assets.githubusercontent.com` để tải xuống) | Kiểm tra cập nhật, nhật ký thay đổi "What's New", tải trình cài đặt | Yêu cầu `GET` thuần với user-agent cố định. Không có token, không có ID cài đặt, không có phiên bản trong header. | **Bật** (kiểm tra khi ứng dụng khởi động) | Settings → System → Updates (tự động kiểm tra); chế độ chỉ cục bộ. Trình cài đặt chỉ được tải sau khi bạn bấm tải xuống/cài đặt. |
| `ipwho.is` | Thời tiết: vị trí gần đúng từ IP của bạn | Không có gì (máy chủ suy ra vị trí từ IP của bạn) | Thời tiết **tắt** | `enable_weather`, `allow_online_weather`, thành phố nhập thủ công (bỏ qua lệnh gọi này), chế độ chỉ cục bộ |
| `geocoding-api.open-meteo.com` | Thời tiết: tra cứu thành phố nhập thủ công | Tên thành phố bạn đã nhập | Thời tiết **tắt** | như trên |
| `api.open-meteo.com` | Dự báo thời tiết | Vĩ độ và kinh độ làm tròn đến 4 chữ số thập phân (khoảng 11 m) | Thời tiết **tắt** | như trên |
| `raw.githubusercontent.com` (AMLL TTML DB) | Lời bài hát đồng bộ | ID bài hát Spotify trong đường dẫn URL | Lời bài hát trực tuyến **bật**; lời bài hát Spotify **tắt** với bản cài mới | Lời bài hát trực tuyến, lời bài hát Spotify, chế độ chỉ cục bộ |
| `music.163.com` (NetEase) | Lời bài hát đồng bộ | Tên bài hát và nghệ sĩ (tìm kiếm), sau đó là ID bài hát | Lời bài hát trực tuyến **bật** | Lời bài hát trực tuyến, chế độ chỉ cục bộ |
| `lyrics.kugou.com` (Kugou) | Lời bài hát đồng bộ | Tên bài hát, nghệ sĩ, thời lượng | Lời bài hát trực tuyến **bật** | như trên |
| `c.y.qq.com` (QQ Music) | Lời bài hát đồng bộ | Tên bài hát, nghệ sĩ | Lời bài hát trực tuyến **bật** | như trên |
| `lrclib.net` | Lời bài hát đồng bộ | Tên bài hát, nghệ sĩ, album, thời lượng | Lời bài hát trực tuyến **bật** | như trên |
| `api.lrcmux.dev` | Lời bài hát đồng bộ | Tên bài hát, nghệ sĩ, thời lượng | Lời bài hát trực tuyến **bật** | như trên |
| `open.spotify.com`, `open.spotifycdn.com`, `api-partner.spotify.com` | Tra cứu ID bài hát Spotify ẩn danh do nhà cung cấp lời bài hát AMLL sử dụng (mục 5) | Mã mật khẩu dùng một lần và dấu thời gian để lấy token ẩn danh; sau đó là tên bài hát và nghệ sĩ làm truy vấn tìm kiếm | Lời bài hát Spotify **tắt** với bản cài mới | Lời bài hát Spotify, lời bài hát trực tuyến, chế độ chỉ cục bộ |
| `www.youtube.com` (`/youtubei/v1/player`, `/api/timedtext`) | Lớp phủ phụ đề YouTube | ID video YouTube và ngữ cảnh máy khách; sau đó là URL rãnh phụ đề mà YouTube trả về | **Bật**, chỉ khi trang Media đang mở và phát hiện có video YouTube. Khi **Lời bài hát trên pill thu gọn** bật (mặc định tắt), cả khi trang Media đóng | Phụ đề, phụ đề YouTube, kiểm tra URL trình duyệt, chế độ chỉ cục bộ |
| `i.ytimg.com`, `www.youtube.com/results`, `/favicon.ico` của trang đang hoạt động trong trình duyệt, trang đang phát và ảnh bìa mà trang đó chỉ định | Ảnh bìa cho bài hát từ trình duyệt/YouTube: ảnh thu nhỏ YouTube được ưu tiên khi biết ID video; nếu không, favicon của trang thay thế biểu tượng trình duyệt (hoặc ảnh bìa bị thiếu); trên các trang khác, ảnh bìa do trang công bố (trên Twitch và Kick là ảnh kênh) | ID video; nếu không biết, dùng tên bài hát (và nghệ sĩ) làm truy vấn tìm kiếm YouTube; tên máy chủ của trang; địa chỉ trang không có query string hay fragment, và không có cookie | **Bật** | `enable_online_artwork_lookup` (không có dòng trong Settings; chỉnh sửa `settings.json`), chế độ chỉ cục bộ |
| Máy chủ bạn nhập (`https://`, `webcal://`, `http://`) | Tab Calendar: nguồn cấp iCal và, khi **Sự kiện tiếp theo trên pill thu gọn** đang bật (mặc định bật), cả khi notch đóng | `GET` với `If-None-Match` / `If-Modified-Since`; chính URL của nguồn cấp | Chưa cấu hình nguồn cấp nào | Nguồn lịch. **Không bị chế độ chỉ cục bộ chặn.** |
| `api.github.com`, qua GitHub CLI (`gh`) bạn đã cài và đăng nhập | **Kiểm tra GitHub** trên pill thu gọn (mục 3.18) | Một truy vấn GraphQL về các pull request đang mở và các kho được đẩy gần nhất, do `gh` gửi bằng phiên đăng nhập của nó; V-Notch Next không đọc token của bạn | **Tắt** | Cài đặt → Kiểm tra GitHub; chế độ chỉ cục bộ |
| LAN: multicast `224.0.0.167:53317`, mọi địa chỉ trong mạng /24 cục bộ của bạn trên cổng 53317, IP và cổng của điện thoại | LocalSend (gửi tới và nhận từ điện thoại và PC; PC này cũng chấp nhận kết nối TCP đến trên cổng 53317) | Xem mục 7 | Bật | `clipboard_localsend`; nhận: `localsend_receive`. **Không bị chế độ chỉ cục bộ chặn.** |
| Chỉ `127.0.0.1` | Máy chủ hook cho coding agent; máy khách OBS WebSocket | Xem mục 6 và 8 | Tắt | `agents_status` / `agents_ask`; `pill_status_obs` hoặc thẻ OBS. **Không bị chế độ chỉ cục bộ chặn.** |
| Trình duyệt mặc định của bạn | Liên kết bạn bấm (trang mô hình Hugging Face, trang mức sử dụng của nhà cung cấp, trang dự án, tìm kiếm web Spotlight) | Trình duyệt, không phải V-Notch Next, liên hệ với trang web. Với tìm kiếm web Spotlight, truy vấn bạn gõ được đặt trong URL tìm kiếm (mặc định `https://www.google.com/search?q=%s`). | Chỉ khi bấm | Chế độ chỉ cục bộ chặn V-Notch Next mở URL |
| `opencode.ai` (OpenCode Go khi không có OMP), `api.github.com` (GitHub Copilot qua GitHub CLI); các chương trình bạn khởi chạy hoặc bật: Codex, Claude Code, Antigravity CLI, GitHub CLI (`gh`), OMP | Theo dõi mức sử dụng AI (mục 6) | Khi không có OMP hoặc OMP không có mục OpenCode Go và công tắc OpenCode Go đang bật, V-Notch Next tự gọi `GET https://opencode.ai/zen/go/v1/usage` bằng khóa do OpenCode CLI lưu (`auth.json`), `OPENCODE_API_KEY` hoặc, trên opencode v2, lấy bằng cách chạy `opencode auth export`, trong header `Authorization`, một header ID phiên của ứng dụng và user agent; khóa chỉ được gửi tới opencode.ai và không được lưu trữ, ghi log hay xuất. Nếu không, bản thân V-Notch Next không gửi gì; các chương trình đó tự liên hệ với nhà cung cấp của chúng | Tắt | `enable_ai_usage_monitoring` và công tắc theo từng nhà cung cấp; chế độ chỉ cục bộ |

Không còn kết nối đi ra nào khác. Không có điểm cuối telemetry, không có SDK phân tích, không có ID cài đặt hay ID thiết bị, không tự động tải lên nhật ký hoặc báo cáo lỗi, không có thăm dò kết nối hay thời gian.

---

## 3. Dữ liệu ứng dụng đọc trên thiết bị của bạn

Phần lớn dữ liệu này chỉ nằm trong bộ nhớ và không bao giờ được ghi ra đĩa hay gửi đi đâu. "Được lưu" bên dưới dẫn tới mục 4.

### 3.1 Nội dung đang phát
Tiêu đề, nghệ sĩ, album, thời lượng, vị trí, ứng dụng nguồn và ảnh bìa của phiên phát hiện tại được đọc từ Windows (System Media Transport Controls). Được giữ trong bộ nhớ. Chỉ dùng để tra cứu lời bài hát và ảnh bìa như mô tả ở mục 2.

### 3.2 Cửa sổ trình duyệt và URL
Khi **Browser URL inspection** bật (mặc định bật), V-Notch Next dùng Windows UI Automation để đọc tiêu đề cửa sổ trình duyệt và URL của tab/thanh địa chỉ, nhằm nhận biết việc phát YouTube và Spotify, ID video YouTube và nguồn trang đang hoạt động cho việc tìm favicon và địa chỉ trang đang phát để tìm ảnh bìa. Chỉ giữ trong bộ nhớ. Tắt trong Settings → Privacy. Tắt tính năng này cũng dừng việc tra cứu phụ đề và ảnh bìa dựa trên ID YouTube.

### 3.3 Cửa sổ và tiến trình
Tiến trình và lớp của cửa sổ tiền cảnh/cửa sổ dưới con trỏ được đọc để phát hiện ứng dụng toàn màn hình, tự động ẩn và chế độ vô hình. Danh sách cửa sổ hiển thị và ID tiến trình được dùng để khớp ứng dụng media. Trạng thái của phím `PrintScreen` và `Win+Shift+S` được thăm dò để notch tự ẩn khi chụp màn hình. V-Notch Next không cài hook bàn phím hay chuột và không ghi lại những gì bạn gõ; phím nóng toàn cục dùng cơ chế `RegisterHotKey` của Windows, chỉ báo chính phím nóng đó.

### 3.4 Clipboard
Văn bản, hình ảnh, tệp và HTML được sao chép vào clipboard Windows sẽ được ghi vào lịch sử clipboard (Cài đặt → Clipboard tray: Tắt, Chỉ văn bản, Hình ảnh và tệp hoặc tất cả; mặc định bật tất cả). Tên và đường dẫn của chương trình nguồn được lưu cùng mỗi mục. Các ứng dụng trong `clipboard_excluded_apps` (mặc định: 1Password, Bitwarden, KeePass, KeePassXC, Dashlane, LastPass, Enpass, NordPass) bị bỏ qua. Văn bản trông nhạy cảm (nguồn từ trình quản lý mật khẩu, JWT, số thẻ, tên tệp bí mật) được gắn cờ và che trong phần xem trước; tự động xóa các mục nhạy cảm tắt theo mặc định (60 giây khi bật). Lưu trữ và giới hạn nằm ở mục 4. Không có công tắc tổng để dừng việc thu thập; hãy tắt các loại bạn không muốn.

### 3.5 Chụp màn hình
Chỉ khi bạn bấm phím nóng chụp. Ảnh chụp màn hình, OCR (OCR tích hợp sẵn của Windows, cục bộ), quét QR (cục bộ) và công cụ chọn màu hoạt động trên bản sao đóng băng của màn hình dưới con trỏ. Ảnh chụp được lưu vào `Pictures\V-Notch` (hoặc thư mục bạn chọn) và/hoặc sao chép vào clipboard (cả hai mặc định bật). Không có gì được tải lên. Bấm vào mã QR hoặc liên kết web trong thẻ chụp sẽ mở nó bằng trình duyệt mặc định của bạn. Giao diện Liquid Glass không chụp màn hình phía sau notch.

### 3.6 Âm thanh
Bộ trộn âm thanh đọc danh sách thiết bị, âm lượng chính, các phiên theo từng ứng dụng (tên, biểu tượng, đồng hồ đo đỉnh) khi trang Audio đang mở. Trình hiển thị âm nhạc phân tích đầu ra hệ thống (loopback) chỉ trong bộ nhớ. Không có gì được lưu hay gửi đi.

### 3.7 Bluetooth, pin, nguồn
Các thiết bị Bluetooth đã ghép đôi, mức pin và trạng thái sóng của chúng; pin hệ thống; và pin của bộ thu 2.4 GHz và thiết bị HID có dây (hiện là bộ thu AULA và Logitech cùng các báo cáo pin HID chung). Với thiết bị HID, V-Notch Next gửi một báo cáo truy vấn mức pin tới thiết bị và đọc phản hồi; ứng dụng không bao giờ ghi cài đặt của thiết bị. Chỉ thăm dò khi trang Battery đang hiển thị. Tên thiết bị và mức pin được lưu đệm (mục 4).

### 3.8 Bộ theo dõi hệ thống, Wi-Fi, VPN, độ sáng, giao diện, nguồn
Bộ đếm CPU, RAM, GPU và thông lượng mạng; tên mạng Wi-Fi đang kết nối và các mạng hiển thị (SSID, cường độ tín hiệu) lấy qua API WLAN của Windows (và `netsh wlan` cho kết nối có hồ sơ đã lưu); VPN có đang kết nối hay không; độ sáng màn hình ngoài (DDC/CI). Tab Controls có thể thay đổi độ sáng, giao diện sáng/tối của hệ thống và ứng dụng (ghi vào `HKCU`), sóng Wi-Fi và Bluetooth, bật/tắt giữ máy luôn thức (`SetThreadExecutionState`), đổi trạng thái luôn nổi trên cùng của cửa sổ đang chọn và chạy khóa, ngủ, khởi động lại, tắt máy kèm xác nhận. Kết nối mạng Wi-Fi mới dùng hồ sơ WLAN tạm thời: mật khẩu chỉ được chuyển cho Windows cho lần kết nối đó, không hồ sơ nào được lưu và ứng dụng không lưu hay ghi log mật khẩu. Viên thu gọn hiển thị thời gian cuộc gọi và nút tắt tiếng micro khi ứng dụng gọi điện dùng micro; nút này chỉ đổi trạng thái tắt tiếng của đầu vào mặc định. Tab Lịch có thể mở liên kết Teams, Zoom hoặc Meet từ sự kiện trong trình duyệt mặc định. Mọi dữ liệu chỉ nằm trong bộ nhớ, trừ nơi đã nêu ở trên.

### 3.9 Chỉ báo quyền riêng tư
Khi **Privacy indicators** bật (mặc định bật), V-Notch Next kiểm tra ứng dụng nào đang mở micro (phiên âm thanh của Windows) và ứng dụng nào đang dùng camera (hoạt động cảm biến của Media Foundation), đồng thời đọc các mục registry `CapabilityAccessManager` của Windows cùng một số dấu hiệu dịch vụ và registry của các công cụ ghi hình đã biết để hiển thị khi micro, camera, chụp màn hình hoặc vị trí đang được sử dụng. Chỉ đọc tên ứng dụng, không bao giờ đọc âm thanh hay hình ảnh. Chỉ trong bộ nhớ.

### 3.10 Thông báo từ ứng dụng khác
Khi **System notifications** bật (mặc định bật), V-Notch Next dùng trình lắng nghe thông báo của Windows (Windows hỏi sự đồng ý của bạn) để hiển thị tên ứng dụng, tiêu đề, nội dung và logo của thông báo toast dưới dạng biểu ngữ. Với thông báo của trình duyệt, dòng ghi nguồn (ví dụ `web.whatsapp.com`) được đọc; khi `enable_online_artwork_lookup` bật và chế độ chỉ cục bộ tắt, V-Notch Next tải `/favicon.ico` của trang đó (thời gian chờ 2 giây, giới hạn 1 MiB) và dùng thay cho logo của trình duyệt. Chỉ trong bộ nhớ.

Để nhận biết thông báo mới mà không phải đọc danh sách mỗi giây, ứng dụng chỉ đọc kích thước và thời điểm ghi cuối của tệp nhật ký ghi trước (WAL) thuộc cơ sở dữ liệu thông báo (`wpndatabase.db-wal`), không bao giờ đọc nội dung tệp. Hai giá trị này chỉ được giữ trong bộ nhớ và không được gửi đi đâu. Áp dụng cho mã nguồn sau phiên bản 0.5.0.

### 3.11 Steam, tải xuống, OBS (chip pill tùy chọn, mặc định tắt)
Tiến độ tải Steam được đọc từ vị trí cài đặt Steam và các manifest thư viện (chỉ đọc), và từ bộ đếm số byte đã ghi mà Windows lưu cho tiến trình `steam.exe` đang chạy (chỉ là một con số; không đọc nội dung tệp hay bộ nhớ của Steam). Tiến độ tải của trình duyệt được suy ra từ sự tăng kích thước của các tệp một phần trong thư mục `Downloads` của bạn (không bao giờ ghi vào). Khi chip **OBS** của pill hoặc thẻ **OBS** được bật, V-Notch Next chỉ kết nối tới máy chủ WebSocket của OBS trên `127.0.0.1` (mục 8). Cổng và mật khẩu bạn nhập trong Cài đặt được ưu tiên; mục nào để trống được đọc từ chính tệp `obs-studio\plugin_config\obs-websocket\config.json` của OBS. Ứng dụng chỉ dùng chúng cho kết nối đó và không sao chép hay ghi log chúng. Thẻ **OBS** đọc tên các cảnh và gửi tới OBS các lệnh bạn bấm (quay, phát trực tiếp, cảnh). **Kết nối với OBS** chỉ thay đổi tệp cấu hình đó khi bạn bấm và khi OBS đang đóng: nó bật máy chủ WebSocket, yêu cầu mật khẩu và tạo một mật khẩu nếu chưa có; để hoàn tác, hãy tắt máy chủ trong OBS ở Công cụ → Cài đặt máy chủ WebSocket.

### 3.12 Tệp thả lên pill
Các tệp bạn thả lên notch đang thu gọn ("shelf") được giữ dưới dạng danh sách đường dẫn chỉ trong bộ nhớ.

### 3.14 Trình khởi chạy Spotlight
Ứng dụng đã cài (Start Menu và thư mục ứng dụng shell), tệp qua Windows Search (và Everything, nếu đã cài), các thư mục cục bộ bạn thêm, và máy tính. Việc khởi chạy một mục hoặc hiển thị tệp do Windows thực hiện. Danh sách mức sử dụng (xem mục 4) được ghi sau mỗi lần khởi chạy. "Search in browser" chuyển văn bản bạn gõ cho trình duyệt mặc định.

### 3.15 Coding agent
Khi trang Agents đang hiển thị hoặc **agents status** bật, V-Notch Next đếm các tiến trình tên `codex`, `claude`, `agy` và `omp` mỗi 2 giây, và đọc 4 KiB đầu và 16 KiB cuối của tệp phiên mới nhất (`*.jsonl`) trong `~/.claude/projects`, `~/.codex/sessions` và `~/.omp/agent/sessions` để suy ra tên dự án. Chỉ trong bộ nhớ. Xem thêm mục 6.

### 3.17 Danh tính hệ thống
Tên máy tính được dùng làm tên thiết bị của bạn trong LocalSend (mục 7). Các biến môi trường như `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `PATH`, `CLAUDE_CONFIG_DIR` được đọc để xác định vị trí tệp và chương trình. SID của người dùng Windows được dùng để đặt tên khóa phiên bản đơn. Ghi chú và lời nhắc bạn gõ được giữ cục bộ (mục 4).

### 3.18 Thông báo trên pill thu gọn, máy nhắc chữ và lời nhắc
Mỗi mục dưới đây chạy trên máy này và, trừ khi nói khác, không lưu gì xuống đĩa và không gửi gì đi.

- **Sự kiện lịch sắp tới** (mặc định bật, chỉ khi đã cấu hình nguồn lịch): nguồn lịch được làm mới khi notch đang đóng, và pill hiện tiêu đề (hoặc "Bận" khi ẩn tiêu đề), thời gian còn lại và liên kết cuộc gọi. Liên kết chỉ mở khi bạn bấm nút tham gia.
- **Kiểm tra GitHub** (mặc định tắt): khi bật, V-Notch Next chạy `gh api graphql` khoảng mỗi phút một lần (mỗi 20 giây khi có kiểm tra đang chạy, thưa hơn sau lỗi) và đọc số, tiêu đề, trạng thái kiểm tra của các pull request đang mở cùng trạng thái kiểm tra nhánh mặc định của các kho bạn đẩy gần nhất. Chỉ giữ trong bộ nhớ; không ghi dữ liệu GitHub xuống đĩa.
- **Máy nhắc chữ**: kịch bản là văn bản clipboard bạn dán bằng nút, lưu dạng văn bản thuần trên máy này (mục 4). **Theo giọng nói** (mặc định tắt) dùng micrô mặc định khi máy nhắc chữ đang chạy và tùy chọn này bật; âm thanh được chép lời trên máy này bằng công cụ gõ bằng giọng nói (mục 3.6), và cả âm thanh lẫn văn bản nhận dạng đều không được lưu, gõ, sao chép, ghi log hay gửi đi.
- **Loại khỏi ảnh chụp màn hình**: khi máy nhắc chữ đang hiện, cửa sổ notch yêu cầu Windows không đưa nó vào ảnh chụp và chia sẻ màn hình. Đây là nỗ lực, không phải bảo đảm: máy ảnh hoặc một số công cụ chụp vẫn có thể ghi lại.
- **Theo màn hình đang được chọn** (mặc định tắt): hai lần mỗi giây, ứng dụng đọc cửa sổ đang được chọn, lớp cửa sổ và màn hình chứa nó, để chuyển notch đến đó.
- **Caps Lock và bố cục bàn phím** (mặc định tắt): bốn lần mỗi giây, ứng dụng đọc Caps Lock có bật không và bố cục của cửa sổ đang được chọn. Ứng dụng không đọc những gì bạn gõ.
- **Lời nhắc nghỉ và uống nước** (mặc định tắt): ứng dụng đọc lần nhập bàn phím hoặc chuột gần nhất cách đây bao lâu, để đếm số phút sử dụng. Số đếm nằm trong bộ nhớ và bắt đầu lại khi ứng dụng khởi động lại.

---

## 4. Dữ liệu lưu trên thiết bị của bạn

Cài đặt nằm trong `%APPDATA%\V-Notch`; mọi thứ khác nằm trong `%LOCALAPPDATA%\V-Notch`, trừ khi có ghi chú khác.

| Mục | Nội dung | Bảo vệ / thời gian lưu giữ |
|---|---|---|
| `settings.json` và bản sao lưu | Mọi tùy chọn, phím nóng, thành phố thủ công, thư mục, nguồn lịch, thứ tự nhà cung cấp. Tối đa 10 bản sao lưu luân phiên `settings.bak-*.json` (bản sao nguyên văn). | Năm giá trị được niêm phong bằng Windows DPAPI (tiền tố `enc:`, chỉ người dùng Windows của bạn đọc được): URL nguồn cấp lịch, mật khẩu OBS WebSocket, mã PIN LocalSend (`localsend_pin`), và các trường khóa API YouTube cũ và cookie Spotify cũ (ứng dụng không dùng). Hồ sơ `.vns` đã xuất không chứa bí mật. |
| Lịch sử clipboard (`clipboard\`) | Các mục, tệp đính kèm, hình ảnh, nhãn, tên và đường dẫn chương trình nguồn | Mã hóa bằng AES-256-GCM; khóa được bảo vệ bằng DPAPI. Mặc định: tối đa 500 mục, 2 GiB, 30 ngày (điều chỉnh được: 10–10000 mục, 64–16384 MB, 1–3650 ngày); dọn mỗi giờ. Kho cá nhân tùy chọn dùng mật mã 6 chữ số (PBKDF2-HMAC-SHA256, 600.000 vòng lặp), có giới hạn tốc độ thử. Bạn có thể xóa các mục hoặc thư mục bất cứ lúc nào. |
| Bộ nhớ đệm lịch (`calendar\`) | Một **bản sao văn bản thuần, không mã hóa** của mọi nguồn cấp iCal (tiêu đề sự kiện, địa điểm, người tham dự) và ETag/Last-Modified của nó. Tên tệp là hàm băm của URL nguồn cấp; bản thân URL không được ghi. | Giữ cho đến khi bạn xóa bộ nhớ đệm hoặc xóa thư mục. |
| Ghi chú và lời nhắc | `notes.json`, `reminders.json` | **JSON thuần, không mã hóa.** |
| Kịch bản máy nhắc chữ (`prompter.json`) | Văn bản bạn dán vào thẻ Teleprompter (tối đa 20.000 ký tự) | **JSON thuần, không mã hóa.** Giữ đến khi bạn dán kịch bản khác hoặc xóa tệp. |
| Nhật ký chạy `vnotch-rs.log` (+ `.old`) | Sự kiện và lỗi có dấu thời gian: ví dụ tên máy chủ của nguồn cấp lịch (không phải URL đầy đủ), tên bài hát và nghệ sĩ của các lần tra cứu lời bài hát, tên tệp của các lần mở LocalSend thất bại | Luôn bật ở mức Info (không có công tắc tắt). Xoay vòng khi bắt đầu phiên mới và ở mức 5 MiB. Mỗi dòng đi qua bộ lọc che các mẫu khóa, token, bearer, JWT và mật khẩu thông dụng. Không bao giờ được tải lên. "Clear log" trong Settings sẽ xóa nó. |
| Bộ nhớ đệm thời tiết | Thành phố, dự báo và vị trí suy ra từ IP (vĩ độ, kinh độ, thành phố) kèm dấu thời gian | Dự báo bị ẩn sau 6 giờ; vị trí IP được phân giải lại sau 2 giờ. |
| Bộ nhớ đệm cập nhật | Bộ nhớ đệm nguồn cấp bản phát hành | – |
| Bộ nhớ đệm không dây | Tên thiết bị, mức pin, trạng thái sạc | – |
| Mức sử dụng Spotlight | Số lần khởi chạy, các mục đã khởi chạy và **văn bản truy vấn gần nhất** (tối đa 100 mục), ứng dụng đã ghim, bí danh | JSON thuần. |
| Màu đã chụp | 12 màu chọn gần nhất | – |
| Tệp nhận qua LocalSend | Trong thư mục của `localsend_save_dir`, hoặc thư mục Downloads của Windows khi để trống | Do bạn quản lý. |
| Ảnh chụp màn hình | Trong thư mục Pictures của bạn (hoặc thư mục bạn chọn) | Do bạn quản lý. |
| Chứng chỉ LocalSend | `localsend-client.pfx`: tự ký, xác định PC này với điện thoại và mã hóa các lần truyền mà nó nhận; mật khẩu là chuỗi cố định `vnotch` (không phải bí mật) | Tạo một lần khi dùng LocalSend lần đầu bằng cách chạy PowerShell `New-SelfSignedCertificate`; mục tạm trong kho Windows được xóa sau đó. |
| Tệp cầu nối Claude | `ai-usage\claude.json`: chỉ phần trăm mức sử dụng và thời điểm đặt lại đã quan sát được. `claude-statusline-chain.json`: lệnh status-line Claude trước đó của bạn. | Xem mục 6. |
| Điểm cuối agents | `agents-endpoint.json`: cổng loopback, token theo từng lần chạy, ID tiến trình | Ghi lại mỗi lần khởi động. |
| Tệp tạm | `%TEMP%\V-Notch\updates\` (trình cài đặt đã tải), `%TEMP%\vnotch-claude-usage` (thư mục làm việc trống) | – |
| Registry Windows | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\V-Notch` (tự khởi động, **mặc định bật**), `HKCU\...\Uninstall\V-Notch`, `HKCU\Software\V-Notch`; `HKCU\...\DirectX\UserGpuPreferences` chỉ khi bạn đặt tùy chọn GPU; giá trị giao diện sáng/tối chỉ khi bạn dùng điều khiển đó | Được trình gỡ cài đặt xóa (các giá trị giao diện bạn đã thay đổi không được hoàn nguyên). |
| Tệp cài đặt | `%LOCALAPPDATA%\Programs\V-Notch` (mặc định), lối tắt, `installed-files.json` | Được trình gỡ cài đặt xóa. |

"Clear cache" trong Settings xóa bộ nhớ đệm thời tiết và cập nhật cùng các thư mục bộ nhớ đệm khác. Nhật ký ứng dụng, lịch sử clipboard, ghi chú, lời nhắc và bộ nhớ đệm lịch là các mục riêng; hãy xóa chúng như mô tả ở mục 12.

---

## 5. Nhà cung cấp lời bài hát, phụ đề và ảnh bìa

Tất cả những điều này bị bỏ qua trong chế độ chỉ cục bộ, và lời bài hát bị bỏ qua khi **Online lyrics** tắt.

- **Lời bài hát.** Với bài hát hiện tại, các nhà cung cấp được thử theo thứ tự đặt trong `lyrics_provider_priority` (mặc định: AMLL TTML DB, NetEase, Kugou, QQ Music, LRCLIB, lrc mux) cho đến khi một nhà cung cấp trả lời. Mỗi nhà cung cấp chỉ nhận dữ liệu nêu ở mục 2.
- **Lời bài hát Spotify (mặc định tắt với bản cài mới).** Nhà cung cấp AMLL được lập chỉ mục theo ID bài hát Spotify. Khi **Spotify lyrics** được bật và Spotify desktop đang phát, V-Notch Next tìm ID đó bằng cách hoạt động như Spotify Web Player công khai mà không đăng nhập: tải trang và script của web player từ `open.spotify.com` / `open.spotifycdn.com`, và yêu cầu một token truy cập **ẩn danh** từ `open.spotify.com` bằng bí mật mật khẩu dùng một lần (TOTP) được nhúng trong ứng dụng, đồng thời dùng user-agent Chrome desktop. Sau đó ứng dụng tìm trong danh mục Spotify tại `api-partner.spotify.com` theo tên bài hát và nghệ sĩ của bạn, với các header `Origin` và `Referer` kiểu trình duyệt. Không có tài khoản, cookie hay mật khẩu Spotify nào được dùng hoặc gửi đi, và token không được lưu. Cách tiếp cận này không chính thức và không được Spotify chứng thực; nó có thể ngừng hoạt động hoặc vi phạm điều khoản của Spotify đối với việc bạn sử dụng. Hãy để cài đặt này tắt nếu bạn không muốn dùng.
- **Phụ đề YouTube.** Yêu cầu các rãnh phụ đề từ YouTube qua giao diện player nội bộ của YouTube, dùng danh tính máy khách Android. Cần phát hiện được ID video YouTube.
- **Ảnh bìa.** Khi một bài hát từ trình duyệt hoặc YouTube có ID video YouTube đã biết, V-Notch Next tải ảnh thu nhỏ YouTube của video đó trước, ngay cả khi Windows cung cấp ảnh bìa (có thể là biểu tượng của chính trình duyệt). Nếu không biết ID, ứng dụng chỉ tải khi Windows không cung cấp ảnh bìa, hoặc tìm trên YouTube theo tên bài hát và nghệ sĩ rồi đọc kết quả đầu tiên, với thời gian chờ tối đa 8 giây (2 giây cho ảnh thu nhỏ theo ID đã biết) và giới hạn 4 MiB. Khi Windows chỉ cung cấp biểu tượng của chính trình duyệt, ứng dụng tải `/favicon.ico` của trang đang hoạt động (thời gian chờ 2 giây, giới hạn 1 MiB) từ thanh địa chỉ khi tính năng kiểm tra URL trình duyệt được bật. Trên kênh Twitch hoặc Kick, và trên mọi trang HTTPS công khai khác khi Windows không cung cấp ảnh bìa hoặc chỉ cung cấp biểu tượng trình duyệt, ứng dụng tải trang đang phát (256 KiB đầu, thời gian chờ 5 giây, không cookie, không query string) và ảnh bìa được chỉ định trong đó (giới hạn 4 MiB). Ảnh tải về được dùng trong bộ nhớ.

---

## 6. Chương trình được khởi chạy và tệp được ghi trong ứng dụng khác

V-Notch Next chỉ khởi chạy các chương trình này khi bạn bật tính năng tương ứng. Bản thân nó không gửi dữ liệu tới nhà cung cấp của chúng, trừ trường hợp dự phòng mức sử dụng OpenCode Go được mô tả bên dưới.

- **Theo dõi mức sử dụng AI (mặc định tắt).** Khi **AI usage monitoring** bật và AI trực tuyến không bị chặn, V-Notch Next chạy: `codex app-server` (Codex), `claude -p /usage` với tính năng lưu phiên, công cụ và hook bị vô hiệu hóa (Claude Code), `omp usage --json` (OMP, cũng cho OpenCode Go khi công tắc của nó bật), `opencode auth export` (OpenCode v2, khi cần), và, nếu được bật, `agy -p /usage` (Antigravity CLI) và `gh api /copilot_internal/user` (GitHub Copilot). Đầu ra của chúng (tên gói, phần trăm sử dụng, thời điểm đặt lại và, nếu bạn cho phép, nhãn tài khoản) được hiển thị trên notch. Các chương trình đó liên hệ với OpenAI, Anthropic, Google, OpenCode (Anomaly/opencode.ai) hoặc nhà cung cấp khác bằng tài khoản của chính bạn và theo điều khoản của họ. Nếu không có OMP hoặc OMP không có mục OpenCode Go và công tắc OpenCode Go đang bật trong khi AI trực tuyến được phép, V-Notch Next tự gọi `GET https://opencode.ai/zen/go/v1/usage`, gửi khóa API do OpenCode CLI lưu (`%USERPROFILE%\.local\share\opencode\auth.json`, mục `opencode-go` hoặc `opencode`), `OPENCODE_API_KEY` hoặc, trên opencode v2, khóa lấy từ lệnh `opencode auth export`, trong header `Authorization`, một header ID phiên của ứng dụng và user agent của nó. Khóa chỉ được gửi tới opencode.ai và không bao giờ được V-Notch Next lưu trữ, ghi log hay xuất. Đường dẫn bạn đặt cho tệp thực thi Codex sẽ được chạy như một chương trình; hồ sơ nhập vào không thể đặt giá trị này.
- **Cầu nối status-line Claude (chỉ khi bạn bấm Install).** Ghi một mục `statusLine` vào `settings.json` của Claude Code để Claude Code chạy `vnotch.exe --claude-statusline`. Cầu nối đọc JSON trạng thái mà Claude Code cung cấp và chỉ lưu phần trăm sử dụng và thời điểm đặt lại. Nếu bạn đã có lệnh status-line, nó được nối chuỗi và vẫn được chạy (giới hạn 5 giây). Một bản sao lưu của tệp được tạo. Remove khôi phục mục của bạn. Trình gỡ cài đặt xóa cầu nối.
- **Hook coding agent (chỉ khi bạn bấm Install hooks).** Thêm các mục hook vào `settings.json` của Claude Code và `hooks.json` của Codex để chạy `vnotch.exe --agent-hook`. Mỗi hook chuyển tiếp tới một máy chủ loopback trên `127.0.0.1` tên agent, sự kiện, ID phiên, **thư mục làm việc**, tên công cụ, một dòng **chi tiết công cụ** và mọi câu hỏi mà agent đặt ra. Máy chủ chỉ chạy khi **agents status** hoặc **agents ask** bật, chấp nhận yêu cầu có token ngẫu nhiên theo từng lần chạy, và dữ liệu vẫn ở trên PC của bạn. Bản sao lưu được tạo trước khi chỉnh sửa và Remove chỉ xóa các mục do V-Notch Next thêm.
- **Các chương trình khác chạy theo yêu cầu của bạn hoặc cho các tính năng:** `netsh` (kết nối hồ sơ đã lưu và ngắt Wi-Fi) và API WLAN của Windows, PowerShell (tạo chứng chỉ), `shutdown` và shell Windows (thao tác nguồn và khởi chạy kết quả Spotlight), và trình cài đặt đã tải khi cập nhật.

---

## 7. LocalSend (mặc định bật)

Khi **LocalSend** bật (`clipboard_localsend`), V-Notch Next triển khai giao thức LocalSend v2 để gửi các mục clipboard và tệp tới điện thoại và PC trong mạng của bạn, và để nhận tệp và văn bản từ chúng. Việc khám phá và máy chủ chạy nền; việc gửi chỉ bắt đầu khi bạn chọn một thiết bị, và một lần truyền nhận được cần bạn trả lời, trừ khi bạn bật chấp nhận tự động.

- **Khám phá:** tự thông báo bằng multicast UDP tới `224.0.0.167:53317`, quét mọi địa chỉ khác trong từng mạng /24 cục bộ của bạn trên cổng 53317, và trả lời yêu cầu trên máy chủ TCP gắn với mọi giao diện mạng trên cổng 53317. Thông báo chứa tên máy tính của bạn (làm bí danh), `Windows` / `desktop`, dấu vân tay chứng chỉ, cổng và giao thức. Các yêu cầu "prepare upload" đến được xử lý như mô tả ở mục **Nhận**.
- **Gửi:** khi bạn chọn một điện thoại, các mục đã chọn được gửi tới đó, bao gồm **tên tệp, kích thước, loại và nội dung của tệp hoặc văn bản**, qua HTTPS (hoặc HTTP nếu điện thoại chỉ hỗ trợ cách đó), xác thực bằng chứng chỉ ở mục 4. Nếu thiết bị nhận yêu cầu mã PIN, bạn nhập nó trong notch và nó chỉ được gửi tới thiết bị đó; V-Notch Next không lưu nó.
- **Nhận:** khi `localsend_receive` bật (mặc định), các thiết bị khác trong mạng của bạn có thể đề nghị gửi tệp và văn bản tới PC này trên cổng TCP 53317. Mỗi đề nghị hiện trong notch cùng tên người gửi và tên, kích thước tệp, và không có gì được lưu cho đến khi bạn chấp nhận; đề nghị bạn không trả lời sẽ bị từ chối sau 120 giây. Chỉ với `localsend_auto_accept` (mặc định tắt) tệp mới được lưu mà không hỏi, còn tin nhắn văn bản luôn được hỏi. Tệp đã chấp nhận được ghi vào thư mục trong `localsend_save_dir` (thư mục Downloads của Windows khi để trống) với tên tệp do người gửi đặt; nếu tên đã tồn tại thì thêm một số, và V-Notch Next không bao giờ xóa các tệp này. Tin nhắn văn bản đã chấp nhận nằm trong bộ nhớ của ứng dụng và không được ghi ra đĩa. Mỗi lúc chỉ chạy một lần truyền. Nếu bạn đặt `localsend_pin`, người gửi phải nhập mã PIN đó trước. Việc truyền tệp và văn bản dùng HTTPS với chứng chỉ ở mục 4; chỉ các thông báo và trang ghép đôi mở từ mã QR dùng HTTP không mã hóa, mà bất kỳ ai trong mạng cũng có thể đọc. Nếu ứng dụng không dùng được chứng chỉ của mình, tính năng nhận sẽ tắt; việc gửi vẫn hoạt động. Tệp đã lưu được đánh dấu là tải về từ máy tính khác (Mark of the Web của Windows), để Windows và các chương trình mở chúng xử lý chúng như tệp tải về, và nút Mở trong notch chỉ mở các tệp ảnh, video, âm thanh, PDF và văn bản thuần phổ biến; với các tệp khác, nó chỉ hiển thị tệp trong thư mục. Sau khi bạn từ chối một lời đề nghị, ứng dụng bỏ qua các lời đề nghị từ thiết bị đó trong 60 giây, và thiết bị gửi hơn 5 lời đề nghị trong 60 giây cũng bị bỏ qua trong 60 giây. Không có gì rời khỏi mạng cục bộ của bạn và không có gì được gửi tới người bảo trì. Tệp bạn chấp nhận đến từ người khác: hãy xử lý chúng như mọi tệp tải về khác và tắt tính năng nhận trên các mạng bạn không tin cậy.
- **Chứng chỉ không được ghim.** Điện thoại dùng chứng chỉ tự ký và V-Notch Next chấp nhận chúng mà không xác minh ai đã ký, như giao thức cho phép. Bất kỳ ai trong mạng của bạn trả lời như một thiết bị LocalSend đều có thể nhận được những gì bạn gửi. Bất kỳ ai truy cập được cổng 53317 đều có thể đề nghị gửi tệp cho bạn. Chỉ dùng LocalSend trên các mạng bạn tin cậy.
- Chế độ chỉ cục bộ không dừng LocalSend. Tắt `clipboard_localsend` để dừng nó.

---

## 8. Kết nối cục bộ

- **Máy chủ agents:** `127.0.0.1` cổng ngẫu nhiên, chỉ khi được bật (mục 6).
- **OBS:** khi chip **OBS** của pill hoặc thẻ **OBS** được bật, V-Notch Next chỉ kết nối tới máy chủ WebSocket của OBS trên `127.0.0.1` (cổng bạn nhập; nếu không thì cổng trong tệp cấu hình của OBS; nếu không thì 4455). Cổng và mật khẩu bạn nhập trong Cài đặt được ưu tiên; mục nào để trống được đọc từ chính tệp `obs-studio\plugin_config\obs-websocket\config.json` của OBS. Ứng dụng chỉ dùng chúng cho kết nối đó và không sao chép hay ghi log chúng. Thẻ **OBS** đọc tên các cảnh và gửi tới OBS các lệnh bạn bấm (quay, phát trực tiếp, cảnh). **Kết nối với OBS** chỉ thay đổi tệp cấu hình đó khi bạn bấm và khi OBS đang đóng: nó bật máy chủ WebSocket, yêu cầu mật khẩu và tạo mật khẩu nếu chưa có; để hoàn tác, hãy tắt máy chủ trong OBS ở Công cụ → Cài đặt máy chủ WebSocket.

Các kết nối này không rời khỏi PC của bạn.

---

## 9. Chế độ chỉ cục bộ

**Chế độ chỉ cục bộ** (mặc định tắt) chặn: thời tiết, kiểm tra cập nhật và nhật ký thay đổi, tải trình cài đặt, thăm dò mức sử dụng AI, tra cứu ảnh bìa, lời bài hát và phụ đề, và mở URL từ ứng dụng. Nếu không đọc được `settings.json`, V-Notch Next khởi động với chế độ chỉ cục bộ bật.

Chế độ này **không** chặn: các nguồn cấp iCal lịch bạn đã cấu hình, LocalSend (khám phá, gửi và nhận qua mạng), các kết nối loopback của OBS và coding agent, và các chương trình bạn đã cài tự chạy (ví dụ hook bên trong Claude Code hoặc Codex). Hãy tắt riêng từng tính năng đó nếu bạn cần thiết lập hoàn toàn ngoại tuyến.

---

## 10. Tải xuống tùy chọn và điều khoản của bên thứ ba

- **Thư viện runtime tùy chọn.** Cắt ảnh bìa thông minh dùng ONNX Runtime và một mô hình phát hiện đối tượng. V-Notch Next không tải xuống hay đi kèm các tệp này. Nếu bạn đặt chúng cạnh ứng dụng, V-Notch Next sẽ nạp chúng; giấy phép của chúng là của nhà phát hành tương ứng.
- **Cập nhật.** Trình cài đặt được tải từ GitHub Releases và chỉ được chấp nhận nếu kích thước và SHA-256 khớp với manifest được ký bằng khóa của dự án nhúng trong ứng dụng. Sau khi bạn xác nhận, ứng dụng thoát và chạy trình cài đặt.

---

## 11. Trẻ em, bảo mật, chia sẻ

- **Trẻ em.** V-Notch Next không hướng tới trẻ em và không cố ý thu thập dữ liệu của bất kỳ ai. Ứng dụng không thu thập dữ liệu cá nhân trên bất kỳ máy chủ nào của người duy trì.
- **Bảo mật.** Các bí mật trong cài đặt và lịch sử clipboard được mã hóa bằng Windows DPAPI và AES-GCM. Chúng bảo vệ trước những người dùng Windows khác và các bản sao của tệp, không bảo vệ trước phần mềm độc hại chạy dưới quyền của bạn. Bộ nhớ đệm lịch, ghi chú, lời nhắc, mức sử dụng Spotlight và nhật ký không được mã hóa. Lưu lượng mạng dùng TLS nếu điểm đến hỗ trợ, trừ các nguồn cấp lịch `http://` thuần hoặc điện thoại mà bạn hoặc giao thức sử dụng. Không có phương pháp nào an toàn tuyệt đối.
- **Không bán hay chia sẻ.** Người duy trì không nhận dữ liệu nào của bạn, nên không thể bán hay chia sẻ. Các yêu cầu mô tả ở mục 2 đi thẳng từ PC của bạn tới điểm đến.
- **Xác minh mã nguồn.** Mã nguồn công khai; bạn có thể kiểm tra và tự dựng bản build.

---

## 12. Quyền kiểm soát, xóa dữ liệu và gỡ cài đặt

- **Settings → Privacy:** chế độ chỉ cục bộ, lời bài hát trực tuyến, AI trực tuyến, phụ đề, thời tiết, chỉ báo quyền riêng tư, kiểm tra URL trình duyệt, xóa nhật ký. **Settings → System → Updates:** tự động kiểm tra cập nhật. Các công tắc khác nằm trong trang cài đặt của từng tính năng (loại clipboard và danh sách loại trừ, LocalSend, nguồn lịch, agents, OBS, v.v.).
- **Xóa dữ liệu:** dùng "Clear log" và "Clear cache" trong Settings; xóa các mục clipboard trong trang clipboard; xóa tệp trong `%APPDATA%\V-Notch` và `%LOCALAPPDATA%\V-Notch` cho mọi thứ còn lại (cài đặt, ghi chú, lời nhắc, bộ nhớ đệm lịch, mức sử dụng Spotlight, chứng chỉ).
- **Gỡ cài đặt:** trình gỡ cài đặt xóa các tệp đã cài, lối tắt, các mục registry tự khởi động và gỡ cài đặt, toàn bộ thư mục `%APPDATA%\V-Notch` và thư mục `%LOCALAPPDATA%\V-Notch` trừ thư mục con `speech\` khi ô giữ vẫn được chọn (cài đặt, bản sao lưu, lịch sử clipboard, ghi chú, lời nhắc, bộ nhớ đệm, nhật ký, chứng chỉ, mô hình nhập liệu bằng giọng nói đã tải khi không được giữ), các tệp trình cài đặt tạm, và mục cầu nối status-line Claude. Trình gỡ cài đặt giữ thư mục `speech\` chứa mô hình nhập liệu bằng giọng nói đã tải, trừ khi bạn bỏ chọn ô "Keep downloaded voice typing models"; gỡ cài đặt im lặng cũng giữ chúng. Trình gỡ cài đặt không xóa ảnh chụp màn hình (chúng nằm trong thư mục Pictures của bạn) hay các mục hook đã thêm vào `hooks.json` của Codex và `settings.json` của Claude Code: hãy dùng "Remove" trong Settings trước khi gỡ cài đặt.
- **Tự khởi động bật theo mặc định** sau khi cài đặt; tắt trong Settings.

---

## 13. Thay đổi chính sách này

Ngày hiệu lực ở trên thay đổi khi chính sách này thay đổi. Phiên bản hiện tại luôn nằm trong kho mã, và các phiên bản trước nằm trong lịch sử của kho. Các thay đổi quan trọng sẽ được mô tả trong ghi chú phát hành. Việc tiếp tục sử dụng V-Notch Next sau khi có thay đổi nghĩa là bạn chấp nhận chính sách đã cập nhật.

---

## 14. Liên hệ

Mở một issue tại [github.com/pendiego/V-Notch-Next/issues](https://github.com/pendiego/V-Notch-Next/issues). Issue là công khai: không đưa dữ liệu cá nhân hoặc bí mật vào đó. Xem thêm [Điều khoản Dịch vụ](TERMS_OF_SERVICE_VI.md).
