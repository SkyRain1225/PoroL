<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" alt="PoroL 아이콘">

# PoroL

**챔피언 통계와 빌드를 보여 주고, 챔피언 선택 화면과 연동하는 Windows 데스크톱 앱**

<img src="https://img.shields.io/badge/Tauri%202-24C8DB?style=for-the-badge&logo=tauri&logoColor=white" alt="Tauri 2">
<img src="https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
<img src="https://img.shields.io/badge/React-149ECA?style=for-the-badge&logo=react&logoColor=white" alt="React">
<img src="https://img.shields.io/badge/TypeScript-3178C6?style=for-the-badge&logo=typescript&logoColor=white" alt="TypeScript">
<img src="https://img.shields.io/badge/Vite-646CFF?style=for-the-badge&logo=vite&logoColor=white" alt="Vite">

[주요 기능](#-주요-기능) · [아키텍처](#-아키텍처) · [파일 구조](#-파일-구조) · [실행 방법](#-개발-실행-방법) · [안전 원칙](#-안전정책-원칙) · [데이터 출처](#-데이터-출처)

</div>

## ✨ 주요 기능

<table>
<tr>
<th width="33%">소환사의 협곡</th>
<th width="33%">칼바람 나락 · 아수라장</th>
<th width="33%">아레나</th>
</tr>
<tr valign="top">
<td>라인·랭크·패치별 티어표<br>승률·픽률·밴률<br>상대 챔피언·듀오 시너지<br>룬·스펠·아이템·스킬 순서</td>
<td>챔피언 티어표와 빌드<br>아수라장 증강체 정보</td>
<td>챔피언 티어표와 빌드<br>증강체 정보</td>
</tr>
</table>

| 🎯 챔피언 선택 연동 | ✅ 매칭 수락 | 🖥️ 트레이와 업데이트 |
| --- | --- | --- |
| 내 챔피언의 빌드를 자동으로 엽니다. 룬은 협곡에서, 아이템 세트는 협곡·칼바람·아수라장·아레나에서, 스펠은 협곡·칼바람·아수라장에서 자동 적용(점멸 D/F) | 자동 수락, 지연 0~8초 | 트레이 상주, Windows 시작 시 실행, 앱 안에서 업데이트 |

## 🧰 기술 스택

| 영역 | 구성 |
| --- | --- |
| 데스크톱 | Tauri 2, Rust 2024 에디션 워크스페이스 |
| 프런트엔드 | React 18, TypeScript 5.7, Vite 6, CSS |
| 통신 및 데이터 | Tokio, reqwest, tokio-tungstenite, Serde |
| Windows 업데이트 | GitHub Releases, minisign 피드 서명, ZIP의 SHA-256 검증, 교체 도우미 `poro-updater.exe` |

## 🧩 아키텍처

```mermaid
flowchart TB
    UI["🖥️ 화면<br>React · ui/"]
    Core["⚙️ 백엔드<br>Tauri · Rust (src-tauri, crates)"]
    Client["🎮 롤 클라이언트<br>LCU"]
    Stats["📊 통계·게임 데이터<br>lol.ps · OP.GG · Data Dragon"]
    Update["📦 GitHub Releases<br>서명된 피드와 ZIP"]

    UI <-->|"명령·이벤트"| Core
    Core <-->|"챔피언 선택·룬 적용"| Client
    Core <-->|"조회·캐시"| Stats
    Core <-->|"새 버전 확인"| Update
```

### 통계 조회

```mermaid
sequenceDiagram
    participant UI as React UI
    participant R as Tauri 백엔드
    participant C as 메모리·디스크 캐시
    participant S as 외부 통계 소스
    UI->>R: 명령 호출 (tauriTierApi.ts)
    R->>C: 캐시 확인
    alt 캐시 사용 가능
        C-->>R: 저장된 데이터
    else 새로 조회
        R->>S: data 크레이트가 요청
        S-->>R: 응답 파싱
        R->>C: 저장
    end
    R-->>UI: 결과 표시
    Note over R,C: 협곡 빌드는 조회에 실패하면 저장본을 사용할 수 있음
```

UI도 조회 결과를 메모리에 캐시하고, 협곡 티어표 스냅샷과 설정은 `localStorage`에 저장합니다.

### 챔피언 선택 연동

```mermaid
sequenceDiagram
    participant L as League 클라이언트
    participant W as Tauri 백엔드 (lcu_watch.rs 등)
    participant UI as React UI
    W->>L: lockfile로 연결 (폴링 + WebSocket)
    L-->>W: 게임 단계·내 챔피언
    W-->>UI: lcu-champ-select
    UI->>W: 룬·스펠·아이템 세트 적용 명령
    W->>L: lcu 크레이트가 적용
    W-->>UI: lcu-champ-select-end
```

룬과 스펠은 LCU 요청으로, 아이템 세트는 추천 아이템 JSON 파일로 적용합니다.

### 자동 업데이트

```mermaid
flowchart LR
    S["latest.json 서명 검증"] --> A["정식 버전 비교<br>update_check"]
    A -->|새 버전| B{"매칭·챔피언 선택·<br>게임 중?"}
    B -->|예| H["자동 설치 보류"]
    B -->|아니오| C["ZIP 내려받기<br>update_install"]
    C --> D["SHA-256·항목 검사"]
    D --> E["PoroL.exe·poro-updater.exe<br>교체"]
    E --> F["앱 재시작"]
```

### 설치와 배포

릴리스에서 `PoroL-<버전>.zip`을 받아 **현재 사용자가 쓸 수 있는 폴더**에 풉니다. `PoroL.exe`와 `poro-updater.exe`를 같은 폴더에 둔 채 `PoroL.exe`를 실행하세요. [PoroL 릴리스](https://github.com/SkyRain1225/PoroL/releases/latest)

실행에는 Microsoft Edge WebView2 Runtime이 필요합니다(Windows 11과 대부분의 Windows 10에는 이미 있음). 없으면 [WebView2 설치 페이지](https://developer.microsoft.com/microsoft-edge/webview2/)에서 설치하세요.

첫 배포 전에는 저장소 밖에 Tauri 서명 키를 생성하고 공개키를 `updater-kit/update.pub`에 복사해야 합니다. 이후 `src-tauri/Cargo.toml`과 `src-tauri/tauri.conf.json`의 버전을 맞춘 뒤 루트에서 `.\release.ps1 -Version 0.1.0 -Notes '변경 내용'`을 실행합니다. 스크립트는 UI를 먼저 빌드하고 서명을 검증한 뒤 수동 업로드할 파일 세 개와 태그를 안내합니다. GitHub CLI로 게시하려면 `-Publish`를 추가하세요. [첫 키 생성 및 배포 절차](updater-kit/README.md#첫-서명-키-준비)

## 📁 파일 구조

```text
.
├── crates/           # Rust 워크스페이스 크레이트
│   ├── app-core/     # 챔피언 선택 감지 로직
│   ├── data/         # 통계 조회·파싱·캐시
│   ├── domain/       # 공용 타입
│   └── lcu/          # League 클라이언트 연동
├── src-tauri/        # Tauri 데스크톱 백엔드
├── ui/               # React/Vite 프런트엔드
├── updater-kit/      # Windows 자체 업데이트
├── assets/           # 공용 이미지
└── release.ps1       # 릴리스 패키지 생성·배포
```

## 📦 주요 모듈 설명

<details>
<summary><b>모듈별 역할 펼쳐 보기</b></summary>
<br>

| 모듈 | 역할 |
| --- | --- |
| `ui/src/App.tsx`와 `ui/src/api/` | 모드·필터·설정과 화면 전환을 관리하고, 통계 조회를 Tauri 명령에 연결합니다. |
| `src-tauri/src/lib.rs`와 `lcu_watch.rs` | Tauri 명령과 상태를 등록하고, LCU 연결·게임 단계·챔피언 선택을 감시합니다. |
| `crates/domain` | 챔피언 ID, 라인, 챔피언 선택 세션, 아이템 세트 등 공용 타입을 정의합니다. |
| `crates/lcu` | 로컬 인증 정보와 LCU 통신을 처리하고, 매칭 수락·룬·스펠·아이템 세트 적용을 구현합니다. |
| `crates/data` | 외부 통계 응답을 파싱하고 티어표·상성·빌드·시너지·증강체 데이터를 캐시합니다. |
| `crates/app-core` | `LcuApi`를 폴링해 챔피언 선택 진입·확정·종료를 이벤트로 만드는 워크스페이스 크레이트입니다. 데스크톱 앱의 감시는 `src-tauri/src/lcu_watch.rs`에서 실행됩니다. |
| `updater-kit` | 새 버전을 조회하고 ZIP을 검증합니다. Windows 실행 파일 교체와 재시작을 처리하며, 교체 또는 재시작에 실패하면 백업 복구를 시도합니다. |

</details>

## 🚀 개발 실행 방법

Windows에서 Rust 안정 툴체인과 Cargo, MSVC C++ 빌드 도구, Microsoft Edge WebView2 런타임, Node.js와 npm을 준비합니다. 잠금 파일의 Vite는 Node.js 18.x, 20.x 또는 22 이상을 지원합니다. LCU 연동을 확인하려면 League of Legends 클라이언트를 실행합니다.

저장소 루트에서 PowerShell로 실행합니다.

```powershell
npm ci
npm --prefix ui ci
npx tauri dev
```

루트의 `package.json`은 Tauri CLI를 설치합니다. `npx tauri dev`는 `src-tauri/tauri.conf.json`의 `beforeDevCommand`에 따라 Vite를 5173번 포트에서 실행합니다. 브라우저에서 UI만 확인하려면 루트에서 `npm --prefix ui run dev`를 실행하면 예시 데이터 화면을 볼 수 있습니다.

## 🧪 테스트

<details>
<summary><b>테스트 명령과 범위 펼쳐 보기</b></summary>
<br>

저장소 루트에서 Rust 단위·통합 테스트를 실행합니다.

```powershell
cargo test --workspace
cargo test --manifest-path updater-kit/Cargo.toml
```

워크스페이스에는 통계 응답 파싱, 캐시 만료, LCU 상태 전이, 아이템 세트 파일 쓰기, 자동 업데이트의 게임 단계 조건을 확인하는 테스트가 있습니다. 업데이트 패키지에는 ZIP 검증과 실행 파일 교체 실패 시 복구를 확인하는 테스트가 있습니다. UI의 `package.json`에 별도 테스트 스크립트는 없으며, `npm --prefix ui run build`는 TypeScript 타입 검사 후 Vite 빌드를 실행합니다.

</details>

## 🔒 안전/정책 원칙

> [!IMPORTANT]
> 코드 주입과 프로세스 메모리 읽기·쓰기를 하지 않습니다. 설치 폴더에 직접 쓰는 파일은 추천 아이템 JSON 한 개뿐입니다.

- 게임 클라이언트의 상태 조회와 API를 통한 설정 변경에는 로컬 LCU만 사용합니다. Riot의 정적 게임 데이터는 공식 Data Dragon에서 가져오며, 화면에 표시하는 외부 통계와 이미지는 아래 출처를 사용합니다.
- 클라이언트나 게임 프로세스에 코드를 주입하거나 프로세스 메모리를 읽고 쓰는 기능은 없습니다. 로컬 연결에 쓰는 League 설치 폴더의 `lockfile`은 읽기만 합니다.
- League 연동 코드가 설치 폴더에 직접 쓰는 파일은 **`Config/Global/Recommended/!porol-0.json` 한 개**입니다. 이 파일을 생성하거나 덮어쓰며, 선택한 챔피언과 현재 LCU 픽의 지도 ID, 추천 아이템 블록과 수량을 상점용 JSON으로 저장합니다. 필요한 디렉터리가 이미 있어야 하며, 경로 검사에서 심볼릭 링크나 Windows 재분석 지점을 거부합니다.
- 룬 페이지 작업, 스펠 변경, 매칭 수락은 LCU 요청으로 처리합니다. 룬 적용 시 삭제 가능한 `PoroL` 접두사 룬 페이지를 교체합니다. 해당 페이지가 없고 슬롯이 가득 차면, 수정 시각이 확인되는 삭제 가능 페이지 중 가장 오래된 페이지를 삭제한 뒤 새 페이지를 만들 수 있습니다.

## 📊 데이터 출처

| 출처 | 사용 데이터 |
| --- | --- |
| League Client Update(LCU) | 로컬 클라이언트의 게임 단계, 매칭 수락 상태, 내 챔피언 선택과 배정 라인 |
| LOL.PS | 소환사의 협곡 티어표, 패치, 빌드, 상성, 듀오 시너지 |
| OP.GG | 칼바람 나락·아레나 티어 및 빌드, 아수라장 챔피언·증강체 목록과 빌드 |
| Blitz | 아레나 챔피언별 증강체 통계와 메타데이터 |
| Riot Data Dragon | 챔피언, 아이템, 룬, 스펠의 메타데이터와 이미지 |
| CommunityDragon | 챔피언 초상화 대체 이미지, 랭크 크레스트 및 일부 UI 이미지 |

---

<div align="center">

<sub><b>Riot 비제휴 고지</b><br>PoroL은 Riot Games와 제휴 관계가 없는 비공식 프로젝트입니다. League of Legends와 관련 명칭 및 자산의 권리는 각 권리자에게 있습니다.</sub>

</div>
