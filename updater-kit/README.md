# PoroL 업데이트 키트

앱은 GitHub Releases의 정식 릴리스에서 `latest.json`과 `latest.json.sig`를 가져옵니다. 내장 공개키로 피드 원본 바이트의 minisign 서명을 검증한 뒤에만 JSON을 읽고 버전을 비교합니다. 공개키가 비어 있거나 서명 검증에 실패하면 확인을 중단합니다.

새 버전의 ZIP은 같은 저장소의 `releases/download/v<버전>/PoroL-<버전>.zip`에서 내려받습니다. 모든 요청은 HTTPS만 사용하며 리다이렉트는 최대 5회입니다. 서명된 피드의 SHA-256과 ZIP이 일치해야 압축을 풉니다. [정식 릴리스 피드](https://github.com/SkyRain1225/PoroL/releases/latest/download/latest.json)

최초 설치 시 릴리스 ZIP을 쓰기 가능한 폴더에 풀고, `PoroL.exe`를 실행합니다. ZIP에는 이 파일 하나만 들어 있습니다. 0.1.0에서 0.1.1로 전환할 때는 ZIP을 수동으로 내려받습니다.

새로고침이나 업데이트 버튼의 백그라운드 작업에서 확인을 호출합니다. 오류도 표시하려면 `check` 대신 `try_check`를 사용합니다.

```rust
let update = poro_update::check(env!("CARGO_PKG_VERSION"));
```

업데이트가 있으면 `UpdateInfo.notes`를 표시할 수 있습니다. 사용자가 설치를 선택하면 아래 코드를 호출합니다. `info`는 확인에서 받은 `UpdateInfo`입니다. 앱에 종료 처리가 있다면 `exit(0)` 대신 기존의 정상 종료 루틴을 호출합니다.

```rust
poro_update::download_and_stage(&info)?.apply_and_restart()?;
std::process::exit(0);
```

앱은 설치 폴더에 자기 복사본을 만들어 헬퍼로 실행합니다. 헬퍼는 설치 잠금을 획득하고 새 실행 파일과 기존 실행 파일의 백업을 설치 폴더에 기록한 뒤 앱에 준비 신호를 보냅니다. 앱이 종료되면 헬퍼가 파일을 교체하고 원래 인자로 재실행합니다. 실제 주 인스턴스가 Tauri 초기화를 끝내고 3초간 살아 있거나 그 전에 정상 종료하면 시작을 확정합니다. 헬퍼는 이 신호를 확인한 뒤 백업을 정리합니다. 정리 오류는 임시 폴더의 `update-error.txt`에 기록합니다.

교체 도중 중단되거나 시작을 확정하기 전에 새 앱과 헬퍼가 모두 종료되면 다음 일반 실행에서 복구합니다. 새 앱이 Tauri 초기화 전의 복구 코드에도 도달할 수 없는 경우에는 살아 있는 헬퍼가 있어야 자동 복원이 가능합니다.

## 첫 서명 키 준비

첫 배포 전에 Windows PowerShell에서 저장소 루트를 열고 한 번 실행합니다. 루트의 npm 패키지가 Tauri CLI를 제공하고 `ui/` 패키지가 프런트엔드 빌드 도구를 제공합니다.

```powershell
npm ci
npm --prefix ui ci
npx --no-install tauri signer generate -w "$HOME\.porol\update.key"
Copy-Item -LiteralPath "$HOME\.porol\update.key.pub" -Destination .\updater-kit\update.pub
```

공개키는 생성된 파일 그대로 저장소에 포함합니다. 개인키는 저장소 밖에 보관하고 백업하세요. 다른 경로에 보관했다면 릴리스 명령에 `-PrivateKeyPath`를 지정합니다. 서명 암호는 Tauri의 프롬프트에 입력하거나 비밀 저장소를 통해 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 환경변수로 전달합니다.

## 릴리스

1. `src-tauri/Cargo.toml`과 `src-tauri/tauri.conf.json`의 버전을 배포할 버전으로 맞춥니다.
2. 루트에서 `.\release.ps1 -Version 0.1.1 -Notes '변경 내용'`을 실행합니다. `-WhatIf`를 추가하면 작업 계획을 볼 수 있습니다.
3. 스크립트가 UI와 실행 파일을 빌드하고 ZIP을 만듭니다. ZIP의 SHA-256을 담은 `latest.json`에 서명하고 앱과 같은 내장 공개키로 검증합니다.
4. GitHub Releases에서 새 태그 `v0.1.1`을 만들고 `dist\PoroL-0.1.1.zip`, `dist\latest.json`, `dist\latest.json.sig`를 그대로 업로드합니다. 시험판(예: `v0.2.0-rc.1`)은 **Set as a pre-release**를 선택합니다.

자동 게시하려면 GitHub CLI에 로그인하고 릴리스 명령에 `-Publish`를 추가합니다. 스크립트는 이미 존재하는 태그를 거부하며 시험판을 prerelease로 게시합니다. 앱은 정식 버전만 자동 업데이트 대상으로 삼습니다.
