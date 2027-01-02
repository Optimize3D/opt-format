# OPT · 대규모 점군을 위한 공간 색인 포맷

[실행 파일](https://github.com/Optimize3D/opt-format/releases/latest) · [형식 명세](FORMAT.ko.md) · [실측 비교](benchmarks/README.md)

**국립목포해양대학교 OPTLab**이 개발한 **Optimize3D 솔루션**은 대용량 점군을 빠르게 가시화하기 위해 OPT를 사용합니다. 연구실은 3차원 계측, 점군 데이터 보존과 실시간 공간 가시화를 연구합니다. [기술 문의와 공동 검증](https://github.com/Optimize3D/opt-format/issues)

## 화면에 필요한 점을 먼저 읽는 구조

1. 파일 끝의 색인에서 공간 경계와 블록 위치를 확인합니다.
2. 대형 파일은 공간에 고르게 분산된 개요 블록부터 읽어 전체 형상을 표시합니다.
3. 확대하거나 회전하면 현재 시야에 겹치는 블록을 추가로 읽습니다. 원래 점과 순서는 그대로 복원됩니다.

**범용 점군**은 드론 사진측량·차량 매핑·레이저 스캔 등에서 얻은 좌표, 색상과 사용자 속성을 지원하는 바이너리 PLY에 담아 OPT 1.2로 저장합니다. **원본 측정점 추적**이 필요한 경우 원래 거리와 격자 주소 등을 OPT 1.3 API에 제공합니다. 1.3의 첫 프로파일은 RTC360과 RTC700입니다. 일반 PLY를 열어 1.3의 거리와 측점 정보를 추정하지 않습니다.

## 예제 열기

[최신 릴리스](https://github.com/Optimize3D/opt-format/releases/latest)에서 운영체제에 맞는 CLI를 받고, [기존 공개 샘플](https://github.com/Optimize3D/opt-format/releases/download/v1.3.0/rtc360-campus.opt)과 같은 폴더에 둡니다. Windows PowerShell은 아래 명령의 `./opt`를 `.\\opt.exe`로 바꾸세요.

```sh
./opt info rtc360-campus.opt
./opt verify rtc360-campus.opt
./opt query rtc360-campus.opt 1.4 -1.9 -1.15 1.8 -1.45 -0.91
./opt decode rtc360-campus.opt campus.ply
```

전수 검사 결과는 116,173점, 영역 안은 42점입니다. 조회 결과에서 측점 번호·격자 행과 열·필터 전 유효 순번과 거리 비트를 확인하세요. 정합 좌표는 PLY의 XYZ로 복원됩니다. 원래의 거리와 각도 모델을 다시 사용하려면 OPT를 보관하세요.

## 공간 블록 및 범위 읽기 SDK (1.3.1)

- 일반 OPT 1.2의 Morton 정렬 순서가 원래 행 순서와 다른 경우에도 블록 읽기를 지원합니다. 파일 규격 1.0–1.3과 기존 v1.3.0 배포 파일은 변경하지 않습니다.
- Rust의 `SpatialIndex::registered_points()`는 선택 블록의 원래 측정 주소, 거리, 국부·정합 좌표, RGBI와 플래그를 반환합니다. `stations()`의 측점 UID·Job·소스 키와 조합해야 원본 측정점을 식별할 수 있습니다.
- `SpatialIndex::open_source()`는 [RangeSource](src/spatial.rs) 구현에서 시그니처·푸터·전체 JSON 색인과 필요한 블록만 읽습니다. HTTP 통신, 변경 불가능한 파일 버전 고정 및 206 Content-Range 확인은 호출자가 구현합니다. 자체 HTTP 클라이언트 및 다단계 LOD 뷰어는 아직 제공하지 않습니다.
- `SpatialIndex::verify()`는 전체 논리 스트림을 확인합니다. 부분 읽기는 전체 검증 또는 파일 인증이 아닙니다. [실측 샘플 테스트](tests/campus.rs)를 참고하세요. 새 인터페이스는 현재 소스 빌드의 Rust API이며 기존 C API는 유지합니다.

## 저장·표시 성능

### OPT 1.3으로 바꾸면 얼마나 줄어드나요?

[국립목포해양대 캠퍼스 조형물](samples/README.md)을 RTC360으로 계측한 **104,122,964점**을 비교했습니다.

| 형식 | 파일 크기 | OPT 1.3 사용 시 절감률 |
|---|---:|---:|
| 바이너리 PLY | 4.06 GB | 92.9% |
| E57 | 3.42 GB | 91.6% |
| OPT 1.3 | 288.78 MB | — |

세 파일에서 복원한 모든 점의 64비트 XYZ 좌표, RGB, 강도, 측점 번호, 행·열 인덱스와 플래그가 순서대로 일치했습니다. E57은 측점 번호와 플래그에 확장 필드를 사용했습니다.

절감률은 이 데이터와 저장 설정에서 측정한 값입니다. OPT 1.3은 스캐너의 거리·각도 정보를 사용했습니다. 일반 PLY나 E57만 입력해 같은 절감률을 기대하기는 어렵습니다. [저장 조건과 재현 방법](benchmarks/README.md#public-file-sizes)

### 갤럭시 탭 S7 별도 실측

| 갤럭시 탭 S7 · 같은 측정점 | OPT 1.2 | OPT 1.3 |
|---|---:|---:|
| 파일 크기 | 2,318.16 MB | 288.40 MB |
| 저장·검사 | 43.78초 | 32.92초 |
| 첫 표시 | 273.87 ms | 136.31 ms |
| 확대 후 상세 표시 | 541.24 ms | 249.80 ms |
| 뷰어 최대 메모리 | 462.81 MiB | 491.50 MiB |

같은 104,122,964점으로 저장·검사 3회와 화면 동작 4회를 측정한 중앙값입니다. [실측표와 원자료](benchmarks/README.md)에서 LAZ 저장 조건, 기기 메모리와 궤도 회전 결과를 확인하세요.

## 150억 점 이상을 다루는 방법

[국립목포해양대 캠퍼스 조형물](samples/README.md)의 실측 104,122,964점을 3,179개 블록으로 분할했습니다. [대규모 색인 예제](examples/scale.rs)는 이 파일을 150곳에 배치해 15,618,444,600개 논리 주소를 다룹니다. 120개 시점에서 읽을 블록을 고르는 CPU 시간은 중앙값 0.447ms입니다. 마지막 시점에서는 31개 블록에서 실제 989,514점을 80.72ms에 복원했습니다. 동일 실측본을 반복한 시험으로 단일 150억 점 아카이브의 저장 및 네트워크 전송, GPU 렌더링과 전체 장면 FPS는 측정 범위에서 제외했습니다. 현재 단일 파일의 JSON 색인 예산은 128 MiB이며 초대형 조사 자료는 여러 파일로 분리해야 합니다.

## 개발자 자료

안정판 Rust 64비트와 C 컴파일러를 설치한 뒤 저장소 최상위에서 실행하세요.

```sh
cargo build --locked --release
cargo test --locked --release
python3 examples/read.py target/release/opt
cargo run --locked --release --example repack -- target/roundtrip.opt
```

- [1.3 생성 예제](examples/registered.rs)와 [부분 조회 예제](examples/read.py)
- [형식 변경 이력과 호환 정책](VERSIONS.md) · [연구 인용](CITATION.cff)
- 코드·기술문서 [Apache 2.0](LICENSE) · [측정 자료 사용 조건](samples/README.md#use-and-attribution)
