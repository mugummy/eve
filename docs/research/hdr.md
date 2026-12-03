# HDR 영상 경로 조사 (계획 3 Task 10)

조사한 때: 2026-12-03. 대상 버전: CEF 158.0.6 (`cef` 크레이트 158.0.0+158.0.6), wgpu 30.0.2, egui-wgpu 0.37.0.

## 요약

**지금 Eve는 HDR 영상을 SDR로 보여 준다.** 화면이 엔진에서 창까지 오는 길에서 8비트 sRGB로 세 번 묶인다.

1. 엔진이 주는 화면: CEF 창 없는 렌더링(OSR)이 넘기는 공유 텍스처는 8비트(RGBA·BGRA)뿐이고, 색 공간 정보가 없다.
   크로미움이 HDR 영상을 그 전에 SDR로 줄여서(톤 매핑) 넘긴다.
2. 창 표면: egui-wgpu가 8비트 형식과 sRGB 색 공간으로 표면을 만든다.
3. 합성: egui 셰이더가 8비트 sRGB(감마) 값으로 섞는다.

1번은 엔진(CEF) 쪽이라 Eve만 고쳐서는 풀 수 없다. 2·3번은 Eve가 바꿀 수 있지만, 1번이 그대로면 바꿔도 밝기가 늘지 않는다.
그래서 다음 계획에서는 **크롬과 같은 결과를 내는지 먼저 측정하고**, CEF가 넓은 형식을 줄 수 있을 때 2·3번을 바꾼다.

## 1. 지금 경로에서 HDR이 눌리는 곳 (코드 근거)

| 단계 | 지금 | 근거 |
|---|---|---|
| CEF 공유 텍스처 형식 | `cef_color_type_t`는 `CEF_COLOR_TYPE_RGBA_8888`, `CEF_COLOR_TYPE_BGRA_8888` 두 가지뿐 (`CEF_COLOR_TYPE_NUM_VALUES = 2`) | CEF 158 `include/internal/cef_types_color.h:45` 부근, 생성 바인딩 `cef-dll-sys-158.0.0+158.0.6/src/bindings/*.rs` (`CEF_COLOR_TYPE_NUM_VALUES = 2`) |
| 공유 텍스처의 색 정보 | `cef_accelerated_paint_info_t`에는 `format`과 `extra`(시각·크기·갱신 영역)만 있고 색 공간·HDR 메타데이터 칸이 없다 | CEF 158 `include/internal/cef_types_osr.h` (`cef_accelerated_paint_info_common_t`), `include/internal/cef_types_linux.h:204-206` |
| wgpu로 가져오기 | 8비트 두 형식만 `Bgra8Unorm`·`Rgba8Unorm`으로 바꾸고 나머지는 오류 | `cef-158.0.0+158.0.6/src/osr_texture_import/common.rs:12-19`, macOS `iosurface.rs:89-90` |
| CPU 화면 (GPU 없을 때) | `on_paint`가 8비트 BGRA를 준다 → `Bgra8Unorm` 텍스처 | `crates/eve-engine/src/cef_backend/render.rs` (`on_paint`), `crates/eve-app/src/window/compose.rs` (`cpu_texture`) |
| 창 표면 형식 | `Rgba8Unorm`·`Bgra8Unorm`이 있으면 그것을 고른다 | `egui-wgpu-0.37.0/src/lib.rs:421-437` (`preferred_framebuffer_format`) |
| 창 표면 색 공간 | `get_default_config`의 기본값(`SurfaceColorSpace::Srgb`)을 그대로 쓴다 | `egui-wgpu-0.37.0/src/winit.rs:133-143` |
| 합성 | 정점 색은 "gamma 0-1", 셰이더가 sRGB↔선형을 바꾸며 8비트 표면에 쓴다 | `egui-wgpu-0.37.0/src/egui.wgsl:5,43-52` |

## 2. 바꿀 길

### 2-1. 엔진: 넓은 형식의 화면을 받기 (가장 먼저 막힌 곳)

- CEF 158의 OSR 공유 텍스처는 8비트만 정의돼 있다 (위 표). 10비트(`RGBA_1010102`)나 반정밀도(`RGBA_F16`)를 주려면 CEF의
  `cef_color_type_t`와 OSR 화면 복사 경로가 넓어져야 한다. 지금 CEF에 그런 옵션은 없다.
- 크롬(창 있는 브라우저)은 OSR을 쓰지 않고 GPU 프로세스가 창에 바로 합성해 HDR을 낸다. OSR을 쓰는 한 Eve는 이 길을 쓸 수 없다.
- 할 수 있는 일
  1. CEF 이슈 트래커에서 OSR HDR 요청을 찾고 없으면 올린다 (공개 저장소: `chromiumembedded/cef`)
  2. 우리 코덱 CEF 빌드(`cef-158.0.6-codecs`)에 패치를 얹는 실험: OSR 복사 대상 형식을 F16으로. 크로미움 쪽 변경이 커서 비용이 크다
  3. 영상만 따로 받는 길(창이 있는 자식 뷰에 영상을 그리게)은 탭·타일·PiP·유리 합성을 모두 다시 짜야 해서 권하지 않는다

### 2-2. 창 표면: wgpu HDR 표면

wgpu 30은 표면 색 공간을 고를 수 있다 (`wgpu-types-30.0.2/src/surface.rs:242` `SurfaceColorSpace`, `:899-914` `SurfaceConfiguration::color_space`, `:501` `SurfaceCapabilities::color_spaces`).

| 운영체제 | 쓸 형식·색 공간 | wgpu 이름 | 근거 |
|---|---|---|---|
| Windows (DX12) | `Rgba16Float` + scRGB 선형 (`DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709`) | `SurfaceColorSpace::ExtendedSrgbLinear` | `surface.rs:286-300` 문서 주석, Microsoft "Using DirectX with high dynamic range displays and Advanced Color" (learn.microsoft.com/windows/win32/direct3darticles/high-dynamic-range) |
| macOS (Metal) | `Rgba16Float` + 확장 선형 sRGB, 레이어의 EDR 켬 (`CAMetalLayer.wantsExtendedDynamicRangeContent`) | `ExtendedSrgbLinear` (wgpu 문서: Metal EDR에 대응) | `surface.rs:295-297`, Apple "Displaying HDR content in a Metal layer" (developer.apple.com/documentation/metal/hdr_content/displaying_hdr_content_in_a_metal_layer) |
| Linux (Vulkan) | `Rgba16Float` + `VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT` (Wayland 색 관리가 있는 합성기에서만) | `ExtendedSrgbLinear` | `surface.rs:295` |

egui-wgpu 0.37은 색 공간을 고르는 설정이 없다 (`winit.rs:133-143`이 기본값을 쓴다). 바꾸려면
`Painter`를 감싸 표면 설정을 직접 하거나 egui-wgpu에 설정을 더하는 패치가 필요하다.

### 2-3. 합성: 선형 반정밀도로 섞기

- egui는 UI 색을 sRGB 감마 값으로 다룬다. HDR 표면에 그릴 때는 UI는 SDR 흰색(보통 80~200 nit)에 맞춰 줄이고, 페이지 텍스처만 1.0 위 값을 그대로 둬야 한다.
- 페이지 텍스처가 8비트인 동안은 1.0 위 값이 없으므로 이 단계는 2-1이 풀린 뒤에만 의미가 있다.

## 3. 다음 계획에 넣을 일과 측정

### 측정 (먼저)

- **HDR 시험 영상**: ffmpeg로 HDR10(BT.2020, PQ, 10비트) 클립을 만든다 (`-pix_fmt yuv420p10le -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc`, VP9 Profile 2와 HEVC Main10)
- **크롬과 같은지**: 같은 HDR 화면에서 같은 클립을 재생하고 (a) 가장 밝은 패치의 화면 밝기, (b) 색 공간이 SDR로 줄어드는지를 비교.
  - 페이지 쪽: `matchMedia('(dynamic-range: high)')`, `screen.colorDepth`, `MediaCapabilities.decodingInfo`의 `hdrMetadataType`·`colorGamut`·`transferFunction` 결과가 크롬과 같은지 (`tests/pages/video.html`에 칸을 더함)
  - 화면 쪽: CI 가상 GPU에는 HDR 화면이 없으므로 실제 HDR 모니터에서 손으로 재는 절차를 문서로 남긴다 (사용자 결정: 실제 GPU 기준)
- **SDR 톤 매핑 품질**: HDR을 SDR로 줄인 결과가 크롬 SDR 화면과 같은지 (같은 프레임 스크린샷의 평균·최대 밝기 차이 ≤ 2%)

### 작업 목록

1. `video.html`에 HDR 판별 결과 칸 (`dynamic_range`, `color_gamut`, `hdr_decode`)과 HDR 시험 클립을 측정에 더하기
2. CEF 이슈 확인·요청 (OSR 공유 텍스처의 F16·10비트, 색 공간 전달)
3. 실험 브랜치: 코덱 CEF 빌드에 OSR F16 패치 → 가져오기(`osr_texture_import`)에 `Rgba16Float` 더하기
4. 2·3이 되면: egui-wgpu 표면을 `Rgba16Float` + `ExtendedSrgbLinear`로 (운영체제가 HDR을 켰을 때만), UI는 SDR 흰색 기준으로 낮춰 합성
5. HDR을 지원하지 않는 화면·설정에서는 지금 경로 그대로 (되돌릴 수 있게 설정 하나로)

### 하지 않는 것

- DRM 영상(넷플릭스 등)의 HDR: 이 프로젝트는 DRM을 건드리지 않는다
