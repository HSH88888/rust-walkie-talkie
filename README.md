# 📻 rust-walkie-talkie

집 와이파이에 연결된 안드로이드 폰 두 대로 실제로 통화하는 워키토키.
**외부 크레이트 0개 · 외부 SDK 0개** — 오디오, 화면, 네트워크를 전부 순수 Rust로 직접 구현했습니다.

| 서버용 `무전기 서버` | 접속자용 `무전기 접속` |
|---|---|
| <img src="docs/server.png" width="240"> | <img src="docs/client.png" width="240"> |

런처 아이콘은 서버가 초록, 접속자가 파랑이라 한 폰에 나란히 있어도 구분됩니다(아이콘은 `tools/gen_icon.py`로 생성).

- 서버 폰이 TCP **7788** 포트 하나로 접속자를 받습니다. 공유기에서는 TCP 7788 하나만 포워딩하면 됩니다.
- 접속자 앱은 저장소의 [`room.txt`](room.txt)에서 `IP:PORT`를 읽어 그 주소로 겁니다.
- 16 kHz 16-bit mono PCM → **4-bit IMA ADPCM** (초당 8,200바이트 ≈ 8 KB/s, 20 ms 프레임), 저지연 AAudio 스트림.
- 화면은 `ANativeWindow` 소프트웨어 버퍼에 직접 그립니다(폰트도 내장 비트맵 아틀라스). AndroidX·Compose·SDL 없음.

## 화면

| 대기 | 수신 호출 | 통화 중 |
|---|---|---|
| <img src="docs/server.png" width="200"> | <img src="docs/incoming.png" width="200"> | <img src="docs/talking.png" width="200"> |

| 접속자 연결됨 | 거는 중 | 주소 직접 입력 |
|---|---|---|
| <img src="docs/client.png" width="200"> | <img src="docs/ringing.png" width="200"> | <img src="docs/keypad.png" width="200"> |

- 가운데 큰 원은 채널 다이얼입니다. 대기 중에는 소나처럼 회전하고, 수신 호출 때는 파동이 퍼지며, 통화 중에는 TX(초록)·RX(파랑) 레벨이 원호로 표시됩니다.
- 서버 화면: `COPY IP`(공인 IP:포트를 클립보드로) · `GITHUB`(room.txt 편집 페이지 열기) · `REFRESH` · `ANSWER` · `HANGUP` · `HANDS-FREE ↔ PTT` 전환.
- 접속자 화면: 방 주소를 눌러 숫자 키패드로 직접 입력 · `REFRESH` · `CALL` · `HANGUP` · `PTT`(누르고 있는 동안 송신) · `HANDS-FREE` 전환.

## 1. 준비: 공유기 포트포워딩

1. 서버로 쓸 폰을 집 와이파이에 연결하고 `무전기 서버` 앱을 엽니다.
2. 앱의 `LOCAL` 줄에 표시되는 **내부 IP**(예: `192.168.0.12`)를 확인합니다.
3. 공유기 관리 화면에서 **TCP 7788 → 192.168.0.12:7788** 포트포워딩(가상 서버/포트 매핑)을 추가합니다.
4. `PUBLIC` 줄에 표시되는 **공인 IP**(예: `121.130.10.4`)를 확인합니다.
   공인 IP가 자주 바뀌면 공유기의 DDNS를 켜 두고, `room.txt`에는 DDNS 주소 대신 현재 공인 IP를 적습니다(앱은 IPv4만 받습니다).

## 2. room.txt 에 주소 알리기

접속자 앱은 시작할 때, 그리고 60초마다 아래 주소를 읽습니다.

```
https://raw.githubusercontent.com/HSH88888/rust-walkie-talkie/main/room.txt
```

`room.txt`는 **`IP:PORT` 한 줄**입니다.

```
121.130.10.4:7788
```

- 기본값 `0.0.0.0:7788`은 "아직 공인 IP를 안 적었다"는 뜻입니다. 이 상태에서는 서버 화면에 `NO PUBLIC IP`, 접속자에게는 접속할 주소가 없다고 표시됩니다.
- `#` 뒤는 주석으로 무시합니다. 빈 줄도 무시합니다.
- 서버 앱의 `GITHUB` 버튼을 누르면 브라우저에서 이 파일의 편집 페이지가 열립니다. 공인 IP를 적고 커밋하면 접속자 앱이 다음 새로고침에서 그 주소를 집어 갑니다.
- 서버 앱의 `COPY IP` 버튼은 `공인IP:7788`을 클립보드에 넣어 줍니다.

## 3. 통화하기

1. 서버 폰: `무전기 서버` 실행 → `LISTENING 0.0.0.0:7788`.
2. 접속자 폰: `무전기 접속` 실행 → `room.txt` 주소 자동 로드 → `READY` (연결됨).
3. 접속자: `CALL` → 서버: `INCOMING CALL!` + 벨소리/진동 → `ANSWER`.
4. 통화 중: 기본은 **핸즈프리**(양쪽이 계속 송신). `HANDS-FREE ON`을 눌러 **PTT**로 바꾸면 `PTT` 패드를 누르고 있는 동안만 송신합니다. 접속자 모드에서 볼륨 위/아래 키로도 PTT를 켜고 끌 수 있습니다.
5. `HANGUP`으로 통화를 끝냅니다. 한 번 연결된 링크는 끊지 않고 대기 상태로 돌아가므로 다시 `CALL`만 누르면 됩니다.

## 구조

```
room.txt                     공인 IP:포트 한 줄 (접속자가 읽는 파일)
rust/walkie-core/            순수 Rust 코어 — 안드로이드 의존성 없음, 호스트에서 테스트
  adpcm.rs                   IMA ADPCM 인코더/디코더 (20 ms = 320샘플 = 164바이트)
  proto.rs                   프레임 직렬화 (HELLO/RING/ACCEPT/REJECT/HANGUP/AUDIO/PING/PONG)
  link.rs                    TCP 링크 (부분 수신 버퍼, 타임아웃, 핸드셰이크)
  ring.rs                    락프리 SPSC PCM 링 (오디오 콜백 ↔ 네트워크 스레드)
  tone.rs                    440/880 Hz 호출음 생성
  room.rs                    room.txt 파싱/검증
  resample.rs                선형 리샘플러 (기기 샘플레이트가 16 kHz가 아닐 때)
rust/walkie-app/             앱 (cdylib, feature로 서버/접속자 빌드)
  engine.rs                  서버 세션 · 접속자 상태 머신 (std 스레드, TCP)
  state.rs                   화면/네트워크/Java가 공유하는 상태
  ui/                        소프트웨어 렌더러 (캔버스, 내장 폰트, 화면, 터치)
  android/ffi.rs             NDK FFI 직접 선언 (native_activity, native_window, input, AAudio, log)
  android/glue.rs            android_native_app_glue 대체 구현 (창/입력/생명주기)
  android/audio.rs           AAudio 입력/출력 스트림과 콜백
  android/jni.rs             Java가 부르는 4개 함수 (정수만 주고받음)
app/java/.../MainActivity.java  NativeActivity 상속 ~250줄: 마이크 권한, 진동, 클립보드, HTTPS 2건
app/manifest-*.xml           서버/접속자 매니페스트 (applicationId 분리)
build.sh                     Gradle 없이 aapt2 → javac → d8 → zipalign → apksigner
tools/gen_font.py            폰트 아틀라스 생성 (Ubuntu Mono 48 px → 8-bit 알파)
tools/pack_apk.py            aapt2 산출물에 classes.dex + libwalkie.so 넣기
```

### 왜 TCP 7788 하나인가

UDP를 쓰면 NAT 뒤에서 포트가 맵핑되지 않거나 대칭 NAT에서 막히기 쉽습니다. TCP 단일 포트에 길이 프리픽스 프레임(`[type:u8][len:u32][payload]`)을 얹으면 공유기에서 포워딩 한 줄만 열면 되고, 제어(RING/ACCEPT/HANGUP)와 오디오가 같은 연결로 순서대로 흐릅니다.

### 지연

20 ms ADPCM 프레임 + AAudio 저지연 모드. 캡처 링은 60 ms 이상 쌓이면 오래된 샘플을 버려 지연이 늘지 않게 합니다(`skip_to_latest`). 실내 와이파이에서 체감 지연은 100 ms 안팎입니다.

## 빌드

요구 사항: Rust(타깃 `aarch64-linux-android`), Android SDK build-tools 34, JDK 17, NDK sysroot. **크레이트는 하나도 받지 않습니다**(`Cargo.lock`에 이 저장소의 두 크레이트만 있습니다).

```sh
sh build.sh            # dist/WalkieServer-v1.0.1.apk, dist/WalkieClient-v1.0.1.apk
sh build.sh --no-rust  # Rust는 그대로 두고 APK 껍데기만 다시
```

`build.sh`는 환경 변수 `ANDROID_SDK_ROOT`, `JAVA_HOME`, `CARGO_HOME`, `RUSTUP_HOME`을 존중하고, 서명 키는 `KS`(기본 `/workspace/downloads/Walkie-signing-keystore.p12`, 별칭 `walkie`, 비밀번호 `walkie2026`)를 씁니다. 키는 저장소에 커밋하지 않습니다.

## 테스트

```sh
cd rust
cargo test -p walkie-core          # 27 유닛 + 2 통합 = 29
cargo test -p walkie-app --test call_flow -- --test-threads=1   # 4 (실제 TCP 호출 흐름)
```

- `walkie-core`: ADPCM 왕복(SNR 15 dB 이상), 프레임 크기 164바이트, 프로토콜 직렬화/절단/크기 초과, room.txt 파싱, 톤, 링 버퍼(스레드), 루프백 `TcpListener`↔`TcpStream` 통화 시나리오.
- `walkie-app`: 가짜 오디오 백엔드로 서버·접속자를 실제 TCP(127.0.0.1)로 붙여 호출→수락→오디오 전송→종료, BUSY 거절, 서버 없음, PTT 게이팅까지 확인합니다.
- 화면은 기기 없이 확인할 수 있습니다: `cargo run --bin preview -- server 1080 2340 out.ppm`.

## 문제 해결

| 증상 | 확인 |
|---|---|
| `INCOMING CALL`이 안 옴 | 서버 폰과 접속자 폰이 같은 와이파이인지, `room.txt`의 IP가 서버의 **공인** IP인지, 공유기 TCP 7788 포워딩이 서버 폰 내부 IP로 되어 있는지 |
| `CANNOT REACH` | 서버 앱이 실행 중인지, 주소를 눌러 직접 입력했을 때 `IP:PORT` 형식인지 |
| 소리가 안 남 | 두 폰 모두 마이크 권한을 허용했는지(화면 상단 `MIC PERMISSION NEEDED`), 미디어 볼륨 |
| `NO PUBLIC IP` | `room.txt`가 아직 `0.0.0.0:7788`. `GITHUB` 버튼으로 공인 IP를 적기 |
| 통화가 20초 뒤 끊김 | 상대가 PING/PONG에 응답하지 못할 때(앱이 백그라운드로 내려간 경우) 링크를 닫습니다 |

## 라이선스

MIT — [LICENSE](LICENSE)
