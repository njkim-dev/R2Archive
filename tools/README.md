# 로컬 자산 생성

Node.js 22.15 이상과 Rust 2024 툴체인을 사용한다. API 프로세스와 자산 변환기는 별도로 빌드한다. 변환기는 초기 입력을 바꾸지 않으며 단계별로 비어 있는 출력 폴더를 사용한다. 원본 게임 폴더, 모델, 음원, 사용자 업로드는 저장소에 포함하지 않는다. 소유하거나 사용 권한이 있는 로컬 입력만 지정한다.

~~~sh
cargo build --release --locked --manifest-path tools/asset-core/Cargo.toml
node tools/archive.mjs --game-root INPUT --output categories.json
node tools/shop.mjs --source INPUT --output STORE --plan --build
node tools/shop.mjs --source INPUT --output STORE --build --unreleased
node tools/assets.mjs --catalog CATALOG_JSON --assets ASSETS --model LOCAL_ENCODER_ONNX --output SEARCH
node tools/assets.mjs --md9 INPUT_MD9 --textures TEXTURE_DIR --output PREVIEW
~~~

별도 Cargo 출력 폴더를 쓰면 R2_ASSET_CORE에 실행 파일의 절대 위치를 지정한다. 검색 인덱스는 별도로 제공한 호환 인코더를 사용한다. Linux에서 ONNX Runtime은 /opt/onnx/libonnxruntime.so 에 둔다. Windows 검증 환경은 실행 디렉터리의 .lab/onnx/onnxruntime.dll 을 쓴다. 원격 모델은 가져오지 않는다. 분할 입력이나 새 버전의 결과는 기존 파일에 덮어쓰지 않는다.

~~~sh
node tools/catalog.mjs --mode refresh --source INPUT --catalog PREVIOUS_JSON --pairs REVIEWED_PAIRS_JSON --output NEXT
node tools/catalog.mjs --mode icons --source INPUT --catalog CATALOG_JSON --plan PLAN_JSON --output ICONS
node tools/catalog.mjs --mode previews --source INPUT --catalog CATALOG_JSON --plan PLAN_JSON --manifest MANIFEST_JSON --image-root LOCAL_OBJECTS_PARENT --output PREVIEWS
node tools/couple.mjs --source INPUT --catalog CATALOG_DIR --output MOTION --audio-info DURATIONS_JSON
node tools/couple.mjs --source INPUT --paired MOTION --manifest MANIFEST_JSON --output PAIRED
node tools/effects.mjs --source INPUT --base MOTION/couple-catalog.json --output EFFECTS --particles
~~~

커플 도구에서 --audio-info를 생략하면 수집 계획만 만든다. 변환 시 길이는 초 단위이며 각 항목에 duration이 필요하다. 효과와 동성 모션은 각 단계의 새 자산과 상위 자산을 함께 보존한다. 선택한 카탈로그의 참조가 모두 해석되는지 먼저 격리 환경에서 확인한다.

검색 인덱스 생성 시 기존 NumPy 아카이브를 재사용하려면 --reuse-index BASIC_NPZ 또는 --reuse OUTFIT_NPZ를 지정한다. 각각 thumbnails와 cls, thumbnails와 features 배열이 필요하다. 고정 길이 유니코드 키와 384차원 float32 배열을 사용한다. 공통 표본 한 건을 재계산해 모델 호환성을 검사한다. 전체 캐시의 출처 검증은 별도로 필요하다. --model-info JSON 파일에 model과 model_revision을 함께 주면 출처를 기록하고, 생략하면 로컬 ONNX 파일의 SHA-256을 사용한다. 로컬 모델을 자동으로 내려받거나 내보내지 않는다.
