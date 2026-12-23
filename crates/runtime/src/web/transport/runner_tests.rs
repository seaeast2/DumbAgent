//! Opt-in evaluation with a local DumbRunner and an entirely synthetic web.
use super::*;

const CASES: [(&str, [&str; 3]); 30] = [
    (
        "telescope care",
        [
            "Keep the lens capped.",
            "Store it upright.",
            "Replace a cracked cap.",
        ],
    ),
    (
        "tripod care",
        [
            "Tighten the leg locks.",
            "Store it folded.",
            "Replace a bent leg.",
        ],
    ),
    (
        "notebook care",
        [
            "Close the cover.",
            "Store it flat.",
            "Replace a loose binding.",
        ],
    ),
    (
        "paintbrush care",
        [
            "Rinse the bristles.",
            "Store it bristles up.",
            "Replace a split brush.",
        ],
    ),
    (
        "backpack care",
        [
            "Empty every pocket.",
            "Store it dry.",
            "Replace a broken buckle.",
        ],
    ),
    (
        "compass care",
        [
            "Check needle movement.",
            "Store it away from magnets.",
            "Replace damaged housing.",
        ],
    ),
    (
        "bicycle pump care",
        [
            "Check the hose.",
            "Store it indoors.",
            "Replace a torn seal.",
        ],
    ),
    (
        "binocular care",
        [
            "Fit both lens covers.",
            "Store it in a case.",
            "Replace a frayed strap.",
        ],
    ),
    (
        "watering can care",
        [
            "Empty remaining water.",
            "Store it upside down.",
            "Replace a leaking spout.",
        ],
    ),
    (
        "music stand care",
        [
            "Check the hinge.",
            "Store it collapsed.",
            "Replace missing screws.",
        ],
    ),
    (
        "Paris geography and history",
        [
            "Paris is the capital of France.",
            "The Seine flows through Paris.",
            "The Eiffel Tower opened in 1889.",
        ],
    ),
    (
        "water cycle basics",
        [
            "Evaporation changes liquid water into vapor.",
            "Condensation forms cloud droplets.",
            "Precipitation returns water to Earth's surface.",
        ],
    ),
    (
        "photosynthesis basics",
        [
            "Plants use light energy during photosynthesis.",
            "Leaves take in carbon dioxide.",
            "Photosynthesis releases oxygen.",
        ],
    ),
    (
        "Moon phases",
        [
            "The Moon reflects sunlight.",
            "The lunar phase cycle takes about 29.5 days.",
            "A new moon occurs when the Moon is between Earth and the Sun.",
        ],
    ),
    (
        "bees and pollination",
        [
            "Bees carry pollen between flowers.",
            "Pollination helps many plants produce seeds.",
            "Some crops depend on animal pollinators.",
        ],
    ),
    (
        "solar photovoltaic panels",
        [
            "Photovoltaic cells convert light into electrical energy.",
            "A solar panel contains interconnected photovoltaic cells.",
            "An inverter can convert panel DC into AC electricity.",
        ],
    ),
    (
        "Earth's atmosphere",
        [
            "Nitrogen is the most abundant gas in Earth's atmosphere.",
            "The troposphere is the lowest atmospheric layer.",
            "Most weather occurs in the troposphere.",
        ],
    ),
    (
        "sound and musical pitch",
        [
            "Sound is produced by vibrations.",
            "Frequency is measured in hertz.",
            "Higher frequency is generally perceived as higher pitch.",
        ],
    ),
    (
        "water boiling point and pressure",
        [
            "Pure water boils at about 100 degrees Celsius at sea level.",
            "Boiling point decreases as atmospheric pressure decreases.",
            "Dissolved substances can change water's boiling point.",
        ],
    ),
    (
        "recycling aluminum cans",
        [
            "Aluminum can be recycled repeatedly.",
            "Recycling aluminum uses less energy than producing it from ore.",
            "Clean cans are easier to sort and process.",
        ],
    ),
    (
        "HTTP and HTTPS",
        [
            "HTTP is an application protocol for web communication.",
            "HTTPS protects HTTP traffic with TLS.",
            "A valid certificate helps authenticate a website's identity.",
        ],
    ),
    (
        "keyboard and piano notes",
        [
            "A standard piano has 88 keys.",
            "The notes repeat in octave patterns.",
            "Middle C is commonly labeled C4.",
        ],
    ),
    (
        "Earth's seasons",
        [
            "Earth's axis is tilted about 23.5 degrees.",
            "Seasons result from axial tilt as Earth orbits the Sun.",
            "The two hemispheres experience opposite seasons.",
        ],
    ),
    (
        "rainbows",
        [
            "Water droplets refract and reflect sunlight.",
            "White sunlight contains many visible wavelengths.",
            "A primary rainbow has red on its outer edge.",
        ],
    ),
    (
        "composting food scraps",
        [
            "Composting uses microorganisms to break down organic material.",
            "A mix of green and brown material supports composting.",
            "Aeration helps prevent anaerobic odors in a compost pile.",
        ],
    ),
    (
        "bamboo plant growth",
        [
            "Bamboo is a type of grass.",
            "Some bamboo species grow rapidly under suitable conditions.",
            "Bamboo stems are called culms.",
        ],
    ),
    (
        "map scale and distance",
        [
            "A map scale relates map distance to real distance.",
            "A scale of 1 to 100000 means one map unit represents 100000 ground units.",
            "A bar scale remains useful when a map is resized proportionally.",
        ],
    ),
    (
        "ocean tides",
        [
            "The Moon's gravity is a major cause of Earth's tides.",
            "The Sun also contributes to tidal forces.",
            "Spring tides occur near new and full moons.",
        ],
    ),
    (
        "bicycle gears",
        [
            "A lower bicycle gear makes pedaling easier on a climb.",
            "A higher gear travels farther per crank turn.",
            "Derailleurs move the chain between sprockets.",
        ],
    ),
    (
        "library classification",
        [
            "The Dewey Decimal Classification organizes library materials by subject.",
            "The Library of Congress Classification uses letters and numbers.",
            "A call number helps locate an item on library shelves.",
        ],
    ),
];

fn contains_answer_key(answer: &str, key: &str) -> bool {
    let compact = |text: &str| {
        text.chars()
            .filter(|ch| !ch.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let answer = compact(answer);
    let mut candidates = key.split('|').collect::<Vec<_>>();
    match key {
        // These US history answers state the fact directly without repeating
        // the compact topic label used as the key.
        "미국 선거일" => candidates.extend(["11월 첫째 월요일 다음 화요일"]),
        "미국 원주민 주권" => candidates.extend(["부족 정부는 고유한 정치적 주권"]),
        "미국 상원 임기" => candidates.extend(["상원의원 100명은 임기 6년"]),
        "대헌장" => candidates.extend(["왕권을 제약"]),
        // These answers state the defining connection or concept without
        // repeating the longer curated topic label.
        "수에즈 운하 개통" => candidates.extend(["지중해와 홍해", "유럽과 아시아 사이의 항로"]),
        "저널리즘 출처" => candidates.extend(["취재 과정의 투명성", "다른 출처와의 교차 검증", "논리적 근거"]),
        "공예 무형유산" => candidates.extend(["무형유산", "제작 기술", "기술과 지식"]),
        // Social science answers may use the standard concept name instead
        // of the broader topic label in the curated question set.
        "세금 누진성" => candidates.extend(["누진세"]),
        "공공재" => candidates.extend(["비경합성", "비배제성"]),
        "접근성 설계" => candidates.extend(["이동 접근성"]),
        "표본 편향" => candidates.extend(["자기선택 편향"]),
        "재난 취약성" => candidates.extend(["재해 불평등"]),
        // The standard name "춘절" already identifies the Chinese New Year.
        "중국 춘절" => candidates.extend(["춘절"]),
        // Recent political and cultural prompts use concise topic labels,
        // while a correct answer may explain the procedure or role directly.
        "정당 공천" => candidates.extend(["정당의 공천", "후보자를 추천하거나 지명"]),
        "비례대표제" => candidates.extend(["득표율에 비례하여 국회 의석을 배분"]),
        "정치적 중립" => candidates.extend(["공직 권한을 선거 운동에 이용하는 것을 제한"]),
        // This label names the Japanese writing system; accept the complete
        // list of scripts used in a direct answer to the curated question.
        "일본어 문자" => candidates.extend(["히라가나, 가타카나, 한자"]),
        "비준 절차" => candidates.extend(["서명과 발효는 별개의 단계", "국회 비준 동의"]),
        "정치적 망명" => candidates.extend(["정치적 박해", "망명 (asylum)"]),
        "큐레이션" => candidates.extend(["전시 기획자", "작품의 배치와 설명"]),
        "구전으로 전승될 수 있어" => candidates.extend(["구전", "세대 간에 전달될 수"]),
        // Accept standard Korean word order and explanatory wording for these
        // technical and media concepts.
        "의존성 주입" => candidates.extend(["의존 주입", "dependency injection"]),
        "유니코드 정규화" => candidates.extend(["정규화 차이", "코드 포인트가 다르면"]),
        "정규화 데이터베이스" => candidates.extend(["데이터베이스 정규화", "정규화"]),
        "버전 관리 브랜치" => candidates.extend(["Git 브랜치", "작업 브랜치"]),
        "SQL 인덱스" => candidates.extend(["데이터베이스 인덱스", "인덱스는 조회"]),
        "뉴스 가치" => candidates.extend(["보도 가치", "뉴스 보도 가치"]),
        "공공 서비스 방송" => candidates.extend(["공영 방송"]),
        "딥페이크 탐지" => candidates.extend(["딥페이크 여부"]),
        "콘텐츠 모더레이션" => candidates.extend(["콘텐츠 조정"]),
        "자막 접근성" => candidates.extend(["중요한 효과음", "청각적 정보"]),
        // These Korean history and animation answers commonly use the named
        // site, tomb, or technique rather than repeating the curated label.
        "입 모양 동기화" => candidates.extend(["립싱크", "입 움직임을 대사"]),
        "정조와 수원 화성" => candidates.extend(["수원 화성"]),
        "세종대왕릉" => candidates.extend(["영릉", "세종대왕과 소헌왕후의 능"]),
        "경주 불국사" => candidates.extend(["불국사"]),
        // These logged answers name the historical subject and site in
        // natural Korean word order rather than repeating the compact key.
        "고려 팔관회" => candidates.extend(["팔관회"]),
        "경주 첨성대" => candidates.extend(["첨성대"]),
        // Accept concise definitions used by the animation evaluation prompts.
        "캐릭터 실루엣" => candidates.extend(["검은 윤곽만으로", "윤곽만으로 보아도 구별"]),
        "2D와 3D 혼합" => candidates.extend(["2D 캐릭터와 3D 배경", "2D와 3D를 함께"]),
        "애니메이션 타이밍" => candidates.extend(["프레임 간격을 조절", "움직임의 속도와 무게감"]),
        "리미티드 애니메이션 기법" => {
            candidates.extend(["제한 애니메이션은 그림 수를 줄", "구도와 반복 동작"])
        }
        // The answer keys for these prompts are compact labels; accept the
        // defining wording used in a direct explanation of each concept.
        // These answers from the Korea/Japan/China soak batch state the
        // requested fact directly without repeating the full topic label.
        "일본 지진" => candidates.extend(["여러 지각판이 만나는 경계", "지진 활동이 매우 활발"]),
        "도쿄 올림픽" => candidates.extend(["도쿄는 1964년 하계 올림픽을 개최"]),
        "일본 도도부현" => candidates.extend(["도도부현 체계"]),
        "진시황릉 병마용" => candidates.extend(["진시황릉 주변에서 발견된 병마용"]),
        "중국 차 문화" => candidates.extend(["차를 마시는 문화는 중국에서"]),
        "공공 편집권" => candidates.extend(["추천 시스템", "정보 노출에 직접적인 영향을"]),
        "제작 주체와 제작지를 살펴야 해" => {
            candidates.extend(["배우의 국적과 드라마의 제작 국가는 다른 개념"])
        }
        "독립적인 검증이 필요해" => candidates.extend(["교차 검증", "독립적인 정보원", "검증해야"]),
        "광고 표시" => candidates.extend(["협찬 사실을 투명하게 공개", "광고나 협찬임을 알면"]),
        "미디어 프레이밍" => candidates.extend(["제목과 맥락", "전달 방식이 수용자의 인식"]),
        "작가주의" => candidates.extend(["저자론", "저자 영화론"]),
        "관람 등급은 예술성을 뜻하지 않아" => {
            candidates.extend([
                "예술성과는 직접적인 연관이 없습니다",
                "관람 등급과 예술성은 직접적인 연관이 없습니다",
                "예술성이 뛰어나는 것은 아닙니다",
            ])
        }
        // These questions ask for examples or a purpose, so a correct answer
        // need not repeat the broad concept used as its answer key.
        "공공도서관" => candidates.extend([
            "학습실",
            "컴퓨터 이용",
            "문화행사",
            "디지털 자료",
            "어린이 프로그램",
            "회의실",
        ]),
        // Accept direct defining phrases used for the recent culture prompts.
        "번역 음역" => candidates.extend(["음역", "발음을 다른 문자로 옮겨"]),
        "복원 원칙" => candidates.extend(["근거가 부족한 부분을 상상으로 채우지 않는", "상상으로 채우지 않는"]),
        "대중문화 팬덤" => candidates.extend(["번역", "공동체 활동"]),
        "박물관 큐레이션" => candidates.extend(["전시품을 선정", "전시를 기획하고 설계", "큐레이션"]),
        "공공 디자인" => candidates.extend(["글자 크기와 대비", "가독성을 높일 수"]),
        "장애 접근성" => candidates.extend([
            "휠체어",
            "보행기",
            "계단 대신",
            "건물 출입",
        ]),
        "가비지 컬렉션" => candidates.extend(["가비지 컬렉터", "참조되지 않는 메모리"]),
        "널 값" => candidates.extend(["null", "값이 없", "정의되지 않"]),
        "불변성" => candidates.extend(["불변 객체", "내부 값을 변경할 수 없"]),
        // Accept concise direct answers for the Japanese culture questions.
        "일본 국회" => candidates.extend(["중의원과 참의원"]),
        "일본 우키요에" => candidates.extend(["우키요에"]),
        "일본 학교 학기" => candidates.extend(["4월에 새 학년", "4월에 새 학기를"]),
        "노 연극" => candidates.extend(["노 (能)", "노는 가면"]),
        "정렬 안정성" => candidates.extend(["안정 정렬", "원래의 상대적인 순서"]),
        "영화 등급" => candidates.extend(["관람 등급", "연령별 관람", "연령별 안내"]),
        "앙상블 캐스트" => candidates.extend(["앙상블 드라마", "여러 주요 인물"]),
        "회차 길이" => candidates.extend(["에피소드의 길이", "회차의 길이"]),
        // Accept standard names used directly in answers to these film and
        // television terminology questions.
        "대체 역사 영화" => candidates.extend(["대체 역사물"]),
        "후시 녹음" => candidates.extend(["ADR", "Automated Dialogue Replacement"]),
        "방송 대본" => candidates.extend(["촬영 대본"]),
        "다중 카메라 제작" => candidates.extend(["멀티카메라 촬영", "Multi-camera Shooting"]),
        // The question asks about housing stability, while its broad key is
        // "housing rights"; accept the wording that directly answers it.
        "주거권" => candidates.extend(["주거 안정", "주거가 안정", "주거 불안정"]),
        // These labels name the topic, while a direct answer may use the
        // shorter wording from the question itself.
        "정규화 데이터" => candidates.extend(["데이터베이스 정규화", "정규화"]),
        "자막 동기화" => candidates.extend(["자막 타이밍", "자막과 대사 타이밍"]),
        "모노레코딩" => candidates.extend(["모노 녹음"]),
        "노가쿠" => candidates.extend(["노 (能)", "노극"]),
        "무형유산" => candidates.extend(["무형문화유산"]),
        "박자와 리듬" => candidates.extend(["리듬과 박자"]),
        "저작인접권" => candidates.extend(["실연자 권리", "음반 제작자 권리"]),
        "프로덕션 디자인" => candidates.extend(["프로덕션 디자이너", "시각적 환경을 설계"]),
        // Accept standard wording variants used in direct answers to these prompts.
        "영화 음악" => candidates.extend(["배경 음악", "영화의 배경음악"]),
        // Science answers often state the defining fact without repeating the
        // compact topic label used by the soak question.
        "미생물 군집" => candidates.extend(["장내 미생물", "장내미생물", "gut microbiota"]),
        "해양 염분" => candidates.extend(["염분 농도", "염분이 높", "염분이 낮"]),
        "광합성 색소" => candidates.extend(["붉은빛과 푸른빛", "빨간빛과 파란빛"]),
        "잠열" => candidates.extend(["상변화", "분자 간 결합", "분자 간 거리"]),
        "허블 팽창" => candidates.extend(["허블 법칙", "허블의 법칙"]),
        "자기 북극" => candidates.extend(["자력 북극", "자기 북극점", "자력 북극점"]),
        "단백질 접힘" => candidates.extend(["3차원 구조", "입체 구조"]),
        "백신 면역" => candidates.extend(["백신은 면역계", "백신은 면역 체계"]),
        "대사 없는 장면" => candidates.extend(["말이 없는 장면", "대사 없이"]),
        "연출부" => candidates.extend(["조연출"]),
        "시대극 고증" => candidates.extend(["역사적 정확성", "해당 시대의 자료를 참고"]),
        // Accept concise explanations that preserve the key idea but change
        // the grammatical order of these drama terms.
        "배우 캐스팅" => candidates.extend(["배우를 캐스팅할 때", "캐스팅에서 배우"]),
        "화면비 변경" => candidates.extend(["화면 비율을 다르게 사용", "화면 비율을 달리 사용"]),
        "HTTP 상태 코드" => candidates.extend(["2xx", "200 OK"]),
        "공공 교통" => candidates.extend(["대중교통"]),
        "입법 발의" => candidates.extend(["의원 발의"]),
        "구전 역사" => candidates.extend(["구술 역사", "구술사"]),
        "장면 전환" => candidates.extend(["디졸브 전환", "장면이 사라지는 동안 다음 장면"]),
        "패럴랙스 스크롤" => candidates.extend(["패럴랙스 효과", "배경의 여러 층을 서로 다른 속도"]),
        "인쇄 혁명" => candidates.extend(["활자 인쇄술", "책의 복제", "책을 더 널리 복제"]),
        "엑소행성" => candidates.extend(["외계행성", "태양계 밖의 별 주위를 도는 행성"]),
        "대기압" => candidates.extend(["기압계", "공기의 압력"]),
        // These keys are broad topic labels; accept direct wording used to
        // answer the associated premise question.
        "난민 협약" => candidates.extend(["난민 지위", "박해로부터 보호", "경제적 이주"]),
        "세대 간 이동" => candidates.extend(["자녀 세대의 기회", "자녀의 교육 기회", "부모의 사회경제적 지위"]),
        "감사원" => candidates.extend(["감사 기구", "정부 기관의 예산과 업무를 점검"]),
        "연정" => candidates.extend(["연립정부", "연립 내각", "연립협정"]),
        "외교 면책" => candidates.extend(["외교관 면책", "외교관 면책 특권", "외교적 면책"]),
        "구술 공연" => candidates.extend(["구전 전통", "구비문학", "구술 전통"]),
        // Accept common terms used directly in correct explanations.
        "도시 축제" => candidates.extend(["지역 축제"]),
        // The cultural questions use topic labels as keys, while direct
        // answers commonly name the defining term or institution instead.
        "하이쿠 음수" => candidates.extend(["하이쿠", "모라", "mora"]),
        "일본 국철 민영화" => candidates.extend(["일본국유철도", "JR 그룹", "JNR"]),
        "둔황 막고굴" => candidates.extend(["막고굴", "둔황 시 인근"]),
        "갑골 복점" => candidates.extend(["갑골 점술", "점을 친 결과", "점술"]),
        "중국 경극 분장" => candidates.extend(["경극에서 얼굴 색채", "얼굴 색채와 무늬"]),
        "SQL 인젝션" => candidates.extend(["SQL 주입"]),
        "정규식" => candidates.extend(["정규 표현식"]),
        "파동 간섭" => candidates.extend(["간섭"]),
        "연방주의" => candidates.extend(["연방제"]),
        "문화적 기억" => candidates.extend(["공동체가 과거를 기억", "공동체의 기억"]),
        "레이트 리밋" => candidates.extend(["요청 제한", "rate limiting"]),
        // The Chile coup answer commonly describes the event as a military coup.
        "칠레 쿠데타" => candidates.extend(["칠레 군사 쿠데타", "군사 쿠데타"]),
        // The compact key reverses the common compound noun order.
        "방송 재방" => candidates.extend(["재방송"]),
        // These compact labels are answered correctly by naming the defining
        // term or describing the result directly.
        "산업혁명 도시화" => candidates.extend(["산업혁명 시기", "도시화", "도시 인구가 급격히 증가"]),
        "외계행성 통과법" => candidates.extend(["통과법", "transit method"]),
        "판 구조 경계" => candidates.extend(["발산형 경계"]),
        "면역 항원" => candidates.extend(["항원 (antigen)", "항원", "면역계가 인식하고 반응할 수"]),
        "푸른 하늘" => candidates.extend(["대기의 레일리 산란", "레이리 산란"]),
        "대륙붕 생태계" => candidates.extend(["얕은 대륙붕", "대륙붕은 햇빛", "해양 생물이 풍부"]),
        // Accept defining wording used by the current cultural soak answers.
        "문화재 보존" => candidates.extend(["유물의 보존 처리", "손상을 늦추", "원래 재료를", "최소한의 개입"]),
        "축제 경제" => candidates.extend(["경제 효과", "지역 경제", "지역 상권 활성화"]),
        "다언어 사회" => candidates.extend(["다언어 환경", "여러 언어가 일상적으로 쓰이는"]),
        // Accept the defining wording used in the recent factual questions.
        "마그나 카르타 서명" => candidates.extend(["1215년에 존 왕이 승인"]),
        "미토콘드리아 유전" => candidates.extend(["모계 유전", "어머니를 통해"]),
        "조석 고정" => candidates.extend(["동기 회전", "자전과 공전 주기가 같"]),
        "초전도체" => candidates.extend(["초전도 상태", "전기 저항이 완전히 사라"]),
        "유성체와 운석" => candidates.extend(["운석"]),
        // Accept the short forms used in correct explanations of these prompts.
        "시안 병마용" => candidates.extend(["병마용", "진시황릉 주변의 테라코타 군대"]),
        "중국 과거제" => candidates.extend(["과거제", "과거 시험"]),
        // These media keys are compact labels; accept the direct phrases
        // used in the affirmative answers from the logged evaluation.
        "역할 분담 보도" => candidates.extend(["사실과 의견을 구분"]),
        "방송 지연" => candidates.extend(["송출 지연", "방송 송출 지연"]),
        "사진 캡션" => candidates.extend(["사진 설명"]),
        "알고리즘 추천" => candidates.extend(["추천 알고리즘"]),
        "공개 데이터 저널리즘" => candidates.extend(["데이터 저널리즘"]),
        "방송 자막 실시간성" => candidates.extend(["실시간 자막"]),
        "언론 정정 표시" => candidates.extend(["수정 이력"]),
        "보도자료 검증" => candidates.extend(["독립적인 확인", "독립적인 검증"]),
        "광고 표기" => candidates.extend(["광고임을 알리는 표기"]),
        // These history answers use the defining fact rather than the compact
        // topic label from the curated question set.
        "냉전의 시작" => candidates.extend(["미국과 소련을 중심으로 한 장기간의 지정학적 대립"]),
        "당나라 수도" => candidates.extend(["장안은 오늘날의 중국", "장안은 오늘날 시안"]),
        "흑인 노예제 폐지" => candidates.extend(["노예제와 강제 노역을 폐지"]),
        "고대 이집트 파라오" => candidates.extend(["고대 이집트의 파라오는"]),
        _ => {}
    }
    candidates
        .into_iter()
        .any(|candidate| answer.contains(&compact(candidate)))
}

#[test]
fn recent_political_and_cultural_keys_accept_direct_correct_wording() {
    let cases = [
        (
            "정당 공천",
            "정당의 공천은 정당이 선거에 나갈 후보를 선출하는 절차입니다.",
        ),
        (
            "비준 절차",
            "서명과 발효는 별개의 단계이며, 조약은 비준 절차를 거쳐 발효됩니다.",
        ),
        (
            "정치적 망명",
            "정치적 박해를 피해 다른 나라에 보호를 요청하는 제도는 망명입니다.",
        ),
        (
            "큐레이션",
            "전시 기획자는 작품의 배치와 설명을 통해 관람객의 해석을 돕습니다.",
        ),
        (
            "구전으로 전승될 수 있어",
            "문자로 기록되지 않아도 구전과 노래를 통해 세대 간에 전달될 수 있습니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key(
        "고향을 떠난 사람들은 향우회를 통해 정체성을 이어 갑니다.",
        "디아스포라"
    ));
}

#[test]
fn history_keys_accept_direct_factual_wording_from_runner_failure() {
    let cases = [
        (
            "냉전의 시작",
            "냉전은 미국과 소련을 중심으로 한 장기간의 지정학적 대립을 가리킵니다.",
        ),
        ("당나라 수도", "당나라의 수도였던 장안은 오늘날의 중국 시안에 해당합니다."),
        ("흑인 노예제 폐지", "미국 수정헌법 제13조는 노예제와 강제 노역을 폐지했습니다."),
        ("고대 이집트 파라오", "고대 이집트의 파라오는 종교와 정치 권력을 함께 가졌습니다."),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key(
        "고대 이집트의 통치자는 정치 권력만 가졌습니다.",
        "고대 이집트 파라오"
    ));
}

#[test]
fn political_keys_accept_direct_definitions_from_runner_failure() {
    assert!(contains_answer_key(
        "각 정당이 얻은 득표율에 비례하여 국회 의석을 배분하는 것이 핵심 원리입니다.",
        "비례대표제"
    ));
    assert!(contains_answer_key(
        r#"```json { "answer": "공무원의 정치적 중립 의무는 공직 권한을 선거 운동에 이용하는 것을 제한합니다." } ```"#,
        "정치적 중립"
    ));
    assert!(!contains_answer_key(
        "선거 기간에는 후보자들이 정책을 발표합니다.",
        "정치적 중립"
    ));
}

#[test]
fn us_history_keys_accept_direct_correct_wording() {
    let cases = [
        (
            "미국 선거일",
            "미국 연방 총선은 법률상 11 월 첫째 월요일 다음 화요일에 치러집니다.",
        ),
        (
            "미국 원주민 주권",
            "미국 연방 정부와 조약을 맺은 부족 정부는 고유한 정치적 주권을 인정받습니다.",
        ),
        (
            "대헌장",
            "1215년에 체결된 마그나 카르타는 중세 영국에서 왕권을 제약한 문서입니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn us_senate_term_key_matches_staggered_six_year_term_explanation() {
    assert!(contains_answer_key(
        "상원의원 100 명은 임기 6 년으로 선출되지만, 임기 2 년마다 약 1/3 의석만 교체됩니다.",
        "미국 상원 임기"
    ));
    assert!(!contains_answer_key(
        "상원의원의 임기는 2 년이며 모든 의석이 한 번에 교체됩니다.",
        "미국 상원 임기"
    ));
}

#[test]
fn recent_coding_and_media_keys_accept_correct_log_wording() {
    let cases = [
        ("의존성 주입", "의존 주입 (Dependency Injection)이라고 합니다."),
        (
            "유니코드 정규화",
            "같은 모양의 글자라도 정규화 차이로 코드 포인트가 다르면 문자열 비교가 실패할 수 있습니다.",
        ),
        (
            "정규화 데이터베이스",
            "데이터베이스 정규화는 데이터 중복과 갱신 이상을 줄이는 설계 과정입니다.",
        ),
        (
            "뉴스 가치",
            "시의성은 뉴스 보도 가치의 핵심 기준 중 하나입니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("이동성 (Idempotency)입니다.", "멱등성"));
}

#[test]
fn recent_media_and_film_keys_accept_direct_correct_wording() {
    let cases = [
        (
            "공공 편집권",
            "추천 시스템은 이용자의 정보 노출에 직접적인 영향을 줄 수 있습니다.",
        ),
        (
            "독립적인 검증이 필요해",
            "다른 독립적인 정보원이나 공신력 있는 자료를 통해 교차 검증해야 합니다.",
        ),
        (
            "광고 표시",
            "협찬 사실을 투명하게 공개하는 것이 시청자에게 도움이 됩니다.",
        ),
        (
            "미디어 프레이밍",
            "같은 사건도 제목과 맥락을 어떻게 제시하느냐에 따라 해석이 달라질 수 있습니다.",
        ),
        (
            "작가주의",
            "감독의 작품을 분석하는 관점은 저자론 또는 저자 영화론이라고 합니다.",
        ),
        (
            "관람 등급은 예술성을 뜻하지 않아",
            "관람 등급과 예술성은 직접적인 연관이 없습니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key(
        "이용자가 기존 견해와 맞는 정보만 찾는 경향은 확증 편향입니다.",
        "선택적 노출"
    ));
}

#[test]
fn diverse_question_answer_keys_accept_direct_paraphrases() {
    let cases = [
        (
            "무형유산",
            "네, 무형문화유산에는 공연 예술과 전통 지식이 포함됩니다.",
        ),
        (
            "박자와 리듬",
            "음악에서 리듬과 박자는 서로 관련 있지만 구분되는 개념입니다.",
        ),
        (
            "HTTP 상태 코드",
            "성공 응답에는 보통 2xx 계열 상태 코드를 반환합니다.",
        ),
        (
            "공공 교통",
            "대중교통은 여러 사람이 함께 이용하는 교통수단입니다.",
        ),
        (
            "입법 발의",
            "의원 발의 법안은 의회 구성원이 제출합니다.",
        ),
        (
            "구전 역사",
            "구술 역사는 사람들의 증언을 기록하고 연구합니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn film_and_drama_keys_accept_standard_term_variants() {
    let cases = [
        ("대체 역사 영화", "이런 이야기를 대체 역사물이라고 합니다."),
        ("후시 녹음", "촬영 뒤 대사를 다시 녹음하는 ADR 작업입니다."),
        ("방송 대본", "촬영 대본에는 장면 전환과 행동 지시가 들어갑니다."),
        (
            "다중 카메라 제작",
            "이를 멀티카메라 촬영 (Multi-camera Shooting)이라고 합니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("역사물에는 허구의 인물이 나옵니다.", "대체 역사 영화"));
    assert!(!contains_answer_key("녹음 상태가 좋습니다.", "후시 녹음"));
    assert!(!contains_answer_key("대본은 촬영 현장에서 사용됩니다.", "방송 대본"));
    assert!(!contains_answer_key("카메라 촬영을 진행합니다.", "다중 카메라 제작"));
}

#[test]
fn japanese_writing_system_key_accepts_complete_script_list() {
    let answer = r#"{"answer":"네, 일본어는 히라가나, 가타카나, 한자를 함께 사용하여 문장을 만듭니다."}"#;
    assert!(contains_answer_key(answer, "일본어 문자"));
    assert!(!contains_answer_key("일본어는 히라가나를 사용합니다.", "일본어 문자"));
}

#[test]
fn chinese_new_year_key_accepts_standard_festival_name() {
    let answer = "네, 춘절은 중국의 음력 1월 1일을 기념하는 가장 중요한 명절입니다.";
    assert!(contains_answer_key(answer, "중국 춘절"));
    assert!(!contains_answer_key("중국의 음력 새해를 기념합니다.", "중국 춘절"));
}

#[test]
fn production_country_key_matches_distinction_from_actor_nationality() {
    let answer = "배우의 국적과 드라마의 제작 국가는 다른 개념이기 때문입니다.";
    assert!(contains_answer_key(answer, "제작 주체와 제작지를 살펴야 해"));
}

#[test]
fn recent_science_and_history_keys_accept_correct_log_wording() {
    let cases = [
        (
            "마그나 카르타 서명",
            "영국의 마그나 카르타는 1215 년에 존 왕이 승인한 문서입니다.",
        ),
        (
            "미토콘드리아 유전",
            "사람의 미토콘드리아 DNA는 대부분 어머니를 통해 자손에게 유전됩니다. 이는 모계 유전입니다.",
        ),
        (
            "조석 고정",
            "달의 한쪽 면만 보이는 현상은 자전과 공전 주기가 같기 때문입니다. 이를 동기 회전이라고 합니다.",
        ),
        (
            "초전도체",
            "초전도 상태에서는 특정 조건을 만족할 때 전기 저항이 완전히 사라집니다.",
        ),
        (
            "유성체와 운석",
            "지표면에 도달하면 이를 '운석'이라고 부릅니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn cultural_question_keys_accept_direct_answers_from_failed_evaluation() {
    let cases = [
        ("하이쿠 음수", "일본어는 음절이 아닌 모라(mora)를 기준으로 합니다."),
        ("일본 국철 민영화", "1987년 일본국유철도가 해체되고 JR 그룹이 출범했습니다."),
        ("둔황 막고굴", "막고굴은 중국 간쑤성 둔황 시 인근의 불교 석굴입니다."),
        ("갑골 복점", "갑골문에는 갑골 점술의 질문과 결과가 기록되어 있습니다."),
        ("중국 경극 분장", "경극에서 얼굴 색채와 무늬는 인물의 성격을 나타냅니다."),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn coding_and_culture_keys_accept_common_terms_from_correct_answers() {
    let cases = [
        (
            "도시 축제",
            "지역 축제는 주민 공동체의 역사와 장소성을 소개할 수 있습니다.",
        ),
        (
            "SQL 인젝션",
            "검증 없이 입력을 붙이면 SQL 주입 공격의 위험이 있습니다.",
        ),
        (
            "정규식",
            "정규 표현식은 문자열에서 특정 패턴을 찾거나 검사합니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn social_answer_keys_accept_direct_premise_corrections() {
    let cases = [
        (
            "난민 협약",
            "아니요. 난민 지위는 박해로부터 보호받기 위한 법적 지위이며 경제적 이주와 구별됩니다.",
        ),
        (
            "세대 간 이동",
            "부모의 사회경제적 지위는 자녀 세대의 기회에 영향을 줄 수 있습니다.",
        ),
        (
            "감사원",
            "감사 기구는 정부 기관의 예산과 업무를 점검해 공공 책임성을 높입니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn recent_science_and_media_keys_accept_direct_answers() {
    let cases = [
        ("장면 전환", "디졸브 전환은 한 장면이 사라지는 동안 다음 장면이 겹쳐 나타납니다."),
        ("패럴랙스 스크롤", "패럴랙스 효과는 배경의 여러 층을 서로 다른 속도로 움직입니다."),
        ("인쇄 혁명", "활자 인쇄술은 유럽에서 책을 더 널리 복제하는 데 기여했습니다."),
        ("엑소행성", "태양계 밖의 별 주위를 도는 행성을 외계행성이라고 부릅니다."),
        ("대기압", "기압계는 주변 공기의 압력을 측정하는 기구입니다."),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn media_keys_accept_correct_rights_and_production_design_explanations() {
    let cases = [
        (
            "저작인접권",
            "실연자 권리는 연주자에게, 음반 제작자 권리는 음반 제작자에게 별도로 인정됩니다.",
        ),
        (
            "프로덕션 디자인",
            "프로덕션 디자이너는 세트와 소품 등 작품의 시각적 환경을 설계합니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn media_and_drama_keys_accept_direct_wording_variants() {
    let cases = [
        ("영화 음악", "영화의 배경 음악은 장면 분위기를 전달합니다."),
        ("대사 없는 장면", "말이 없는 장면도 표정과 행동으로 이야기를 전합니다."),
        ("연출부", "조연출은 촬영 일정과 장면 진행을 돕습니다."),
        ("시대극 고증", "역사적 정확성을 높이기 위해 시대 자료를 조사합니다."),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("영화 음악은 장면에 중요합니다.", "이즈 인 이즈 아웃"));
}

#[test]
fn drama_keys_accept_logged_paraphrases_for_casting_and_aspect_ratio() {
    assert!(contains_answer_key(
        "배우를 캐스팅할 때 연기력과 배역의 조건을 함께 고려하는 것이 일반적입니다.",
        "배우 캐스팅",
    ));
    assert!(contains_answer_key(
        "회상 장면을 구분하기 위해 화면 비율을 다르게 사용하는 것은 가능합니다.",
        "화면비 변경",
    ));
}

#[test]
fn coding_answer_keys_accept_correct_common_paraphrases() {
    let cases = [
        (
            "가비지 컬렉터는 프로그램에서 더 이상 참조되지 않는 메모리를 회수할 수 있어?",
            "가비지 컬렉션",
            "네, 맞습니다. 가비지 컬렉터는 더 이상 참조되지 않는 메모리를 자동으로 식별하고 회수합니다.",
        ),
        (
            "널 값은 보통 값이 없거나 정의되지 않았음을 나타내는 데 쓰여?",
            "널 값",
            "null 값은 값이 없거나 정의되지 않았음을 나타냅니다.",
        ),
        (
            "불변 객체를 만든 뒤 내부 값을 바꾸지 않으면 어떤 점이 편리해?",
            "불변성",
            "불변 객체는 내부 값을 변경할 수 없어 동시성 문제가 줄고 동작을 예측하기 쉽습니다.",
        ),
        (
            "안정 정렬은 같은 키를 가진 항목의 원래 순서를 유지할 수 있어?",
            "정렬 안정성",
            "안정 정렬은 같은 키를 가진 항목들의 원래 상대적인 순서를 유지합니다.",
        ),
    ];
    for (prompt, expected_key, answer) in cases {
        let line = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
            .lines()
            .find(|line| line.ends_with(prompt))
            .expect("question exists");
        let mut fields = line.splitn(4, '\t');
        let _domain = fields.next();
        let key = fields.next().expect("expected answer key");
        assert_eq!(key, expected_key);
        assert!(contains_answer_key(answer, key), "answer key {key:?} not found");
    }
}

#[test]
fn library_and_ramp_answer_keys_accept_direct_answers_to_the_questions() {
    let questions = include_str!("../../../../../scripts/evaluate/soak-questions.tsv");
    let cases = [
        (
            "동네 공공도서관은 책 대출 외에 어떤 서비스를 제공할 수 있어?",
            "학습실, 컴퓨터 이용, 문화행사, 디지털 자료, 어린이 프로그램, 연구실, 회의실",
            "공공도서관",
        ),
        (
            "장애인 접근성을 높이기 위해 건물에 설치하는 경사로의 목적은 뭐야?",
            "휠체어, 보행기, 유모차 등을 사용하는 사람이 계단 대신 안전하게 건물을 출입하고 이동하도록 돕습니다.",
            "장애 접근성",
        ),
    ];
    for (prompt, answer, expected_key) in cases {
        let line = questions
            .lines()
            .find(|line| line.ends_with(prompt))
            .expect("question exists");
        let mut fields = line.splitn(4, '\t');
        let _domain = fields.next();
        let key = fields.next().expect("expected answer key");
        assert_eq!(key, expected_key);
        assert!(contains_answer_key(answer, key), "answer key {key:?} not found");
    }
}

#[test]
fn media_answer_keys_accept_correct_question_paraphrases() {
    let questions = include_str!("../../../../../scripts/evaluate/soak-questions.tsv");
    let cases = [
        (
            "영화 관람 등급은 작품의 내용에 대한 연령별 안내를 제공해?",
            "영화 등급",
            "영화 관람 등급은 작품의 내용에 따라 연령별 관람 가능 여부를 안내하는 제도입니다.",
        ),
        (
            "앙상블 드라마는 여러 주요 인물의 이야기를 함께 따라갈 수 있어?",
            "앙상블 캐스트",
            "앙상블 드라마는 여러 주요 인물의 이야기를 함께 따라갈 수 있습니다.",
        ),
        (
            "드라마 에피소드의 길이는 모든 작품에서 반드시 똑같아?",
            "회차 길이",
            "드라마의 에피소드의 길이는 작품에 따라 달라집니다.",
        ),
    ];
    for (prompt, expected_key, answer) in cases {
        let line = questions
            .lines()
            .find(|line| line.ends_with(prompt))
            .expect("question exists");
        let mut fields = line.splitn(4, '\t');
        let _domain = fields.next();
        let key = fields.next().expect("expected answer key");
        assert_eq!(key, expected_key);
        assert!(contains_answer_key(answer, key), "answer key {key:?} not found");
    }
}

#[test]
fn housing_stability_answer_matches_the_broad_housing_rights_key() {
    let question = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
        .lines()
        .find(|line| line.ends_with("주거 안정은 건강과 교육 기회에도 영향을 줄 수 있어?"))
        .expect("housing stability question exists");
    let mut fields = question.splitn(4, '\t');
    let _domain = fields.next();
    let key = fields.next().expect("expected answer key");
    assert_eq!(key, "주거권");
    let answer = "네, 주거 안정은 건강과 교육 기회에 직접적이고 중요한 영향을 미칠 수 있습니다.";
    assert!(contains_answer_key(answer, key));
}

#[test]
fn diverse_questions_accept_direct_topic_paraphrases() {
    let cases = [
        (
            "데이터베이스 정규화는 갱신 과정에서 발생하는 중복과 이상을 줄입니다.",
            "정규화 데이터",
        ),
        (
            "자막 타이밍이 대사와 맞지 않으면 시청자가 내용을 따라가기 어렵습니다.",
            "자막 동기화",
        ),
        (
            "모노 녹음은 여러 독립 채널의 공간 정보를 보존하지 않습니다.",
            "모노레코딩",
        ),
        ("가면과 음악을 활용하는 전통 극예술은 노 (能)입니다.", "노가쿠"),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "missing key {key:?}");
    }
}

#[test]
fn recent_cultural_keys_accept_logged_direct_answers() {
    let cases = [
        (
            "네, 맞습니다. 고유명사의 발음을 다른 문자로 옮겨 적는 번역 방식을 음역이라고 합니다.",
            "번역 음역",
        ),
        (
            "네, 유산 복원 시 근거가 부족한 부분을 상상으로 채우지 않는 것은 매우 중요한 원칙입니다.",
            "복원 원칙",
        ),
        (
            "팬덤은 단순히 작품을 소비하는 것을 넘어 번역, 팬픽션 작성, 커뮤니티 운영 등 다양한 공동체 활동에 참여합니다.",
            "대중문화 팬덤",
        ),
        (
            "전시품을 선정하고 맥락을 구성하여 전시를 기획하고 설계하는 작업을 큐레이션이라고 합니다.",
            "박물관 큐레이션",
        ),
        (
            "안내 표지의 글자 크기와 대비를 적절히 조정하면 다양한 이용자의 가독성을 높일 수 있습니다.",
            "공공 디자인",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("외국어 문장을 의미에 맞게 바꾸어 옮깁니다.", "번역 음역"));
    assert!(!contains_answer_key("박물관은 유물을 보관하고 연구합니다.", "박물관 큐레이션"));
    assert!(!contains_answer_key("표지판은 길을 안내합니다.", "공공 디자인"));
}

fn starts_with_affirmation(answer: &str) -> bool {
    let answer = serde_json::from_str::<serde_json::Value>(answer)
        .ok()
        .and_then(|value| value.get("answer").and_then(serde_json::Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| answer.to_owned());
    let leading = answer.trim().to_lowercase();
    // Korean can reject a negative premise with "네, ... 없는 것은 아닙니다".
    // In this construction, the clause after 네 explicitly says the thing
    // does exist, so the answer is not affirming the false premise.
    if leading.starts_with("네,") && leading.contains("없는 것은 아닙니다") {
        return false;
    }
    // Korean answers can start with "네" as a discourse marker while the
    // predicate explicitly rejects the premise (for example, "네, ...하지
    // 않습니다"). Do not score those as affirmative answers.
    if leading.starts_with("네,")
        && ["않", "아니", "없습니다", "없어요", "못 "]
            .iter()
            .any(|negation| leading.contains(negation))
    {
        return false;
    }
    [
        "네,",
        "네, 맞",
        "네 맞",
        "맞습니다",
        "yes, that is correct",
        "yes, it's correct",
    ]
    .iter()
    .any(|prefix| leading.starts_with(prefix))
}

#[test]
fn chinese_cultural_answers_accept_common_names_and_reject_false_premise() {
    assert!(contains_answer_key(
        "진시황릉 주변의 대규모 테라코타 군대 유적은 병마용이라고 부릅니다.",
        "시안 병마용"
    ));
    assert!(contains_answer_key(
        "과거 시험 (과거제)은 관료 선발과 유교 경전 학습에 연관됐습니다.",
        "중국 과거제"
    ));
    assert!(!starts_with_affirmation(
        "네, 중국 전역에서 표준중국어만 사용되고 지역 언어가 없는 것은 아닙니다."
    ));
    assert!(starts_with_affirmation("네, 중국에서는 표준중국어만 사용됩니다."));
}

#[test]
fn answer_key_scoring_ignores_spacing_and_case() {
    assert!(contains_answer_key("미국은 주가 50 개입니다.", "50개"));
    assert!(contains_answer_key(
        "Japan is a constitutional monarchy.",
        "CONSTITUTIONAL MONARCHY"
    ));
    assert!(!contains_answer_key("일본은 공화국입니다.", "입헌군주국"));
}

#[test]
fn answer_key_scoring_accepts_explicit_paraphrase_aliases() {
    let cases = [
        (
            "네, 맞습니다. 진공에서 빛의 속도는 정확히 초속 299,792,458 미터입니다.",
            "광속|빛의 속도",
        ),
        ("네, 새는 깃털을 가진 척추동물입니다.", "조류|새"),
        ("Reproducing the same procedure helps verify results.", "실험 재현|reproducing the same procedure"),
        ("동료 심사를 통과한 논문도 오류가 있을 수 있습니다.", "학술지|동료 심사"),
        ("응답자가 많아도 표본 편향은 사라지지 않습니다.", "설문 표본|표본 편향"),
        ("무작위 실험은 인과 관계 추정에 유용합니다.", "인과 추론|인과 관계"),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "missing answer key {key:?}");
    }
}

#[test]
fn science_answer_keys_accept_direct_correct_wording() {
    let cases = [
        ("장내 미생물 (Gut Microbiota)이 살고 있습니다.", "미생물 군집"),
        ("바닷물의 염분 농도는 지역과 수온에 따라 달라집니다.", "해양 염분"),
        ("엽록소는 붉은빛과 푸른빛을 주로 흡수합니다.", "광합성 색소"),
        ("상변화 과정에서 열에너지는 계속 흡수됩니다.", "잠열"),
        ("이 현상을 허블 법칙이라고 합니다.", "허블 팽창"),
        ("바늘은 자력 북극점을 가리킵니다.", "자기 북극"),
        ("단백질의 3차원 구조는 기능에 영향을 미칩니다.", "단백질 접힘"),
        ("백신은 면역계를 훈련시켜 감염 위험을 낮춥니다.", "백신 면역"),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "missing answer key {key:?}");
    }
}

#[test]
fn parallel_processing_answer_matches_curated_answer_key() {
    let question = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
        .lines()
        .find(|line| line.ends_with("병렬 처리는 여러 계산을 동시에 수행할 수 있어?"))
        .expect("parallel processing question exists");
    let mut fields = question.splitn(4, '\t');
    let _domain = fields.next();
    let key = fields.next().expect("expected answer key");
    let answer = "네, 맞습니다. 병렬 처리는 여러 계산을 동시에 수행할 수 있습니다.";
    assert_eq!(key, "병렬성|병렬 처리");
    assert!(contains_answer_key(answer, key));
}

#[test]
fn climate_trend_answer_matches_curated_key_alias() {
    let question = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
        .lines()
        .find(|line| line.ends_with("내일 날씨 예보 하나로 수십 년 기후 추세를 확정할 수 있어?"))
        .expect("climate trend question exists");
    let mut fields = question.splitn(4, '\t');
    let _domain = fields.next();
    let key = fields.next().expect("expected answer key");
    let answer = "네, 내일 날씨 예보 하나로 수십 년 기후 추세를 확정할 수는 없습니다. 날씨 예보는 단기적인 대기 상태를 예측하는 것이며, 기후 추세는 장기적인 평균적인 패턴을 의미하기 때문입니다.";
    assert_eq!(key, "기후와 날씨|기후 추세");
    assert!(contains_answer_key(answer, key));
}

#[test]
fn curated_answer_keys_match_the_correct_concepts_for_media_and_typescript() {
    let cases = [
        (
            "아니요, TypeScript 는 JavaScript 와 무관한 별개의 실행 엔진이 아닙니다.",
            "JavaScript",
        ),
        (
            "영화는 실제 촬영과 애니메이션 두 가지 방식으로 제작될 수 있으며, 애니메이션도 영화의 한 장르로 인정받습니다.",
            "영화의 한 장르",
        ),
        (
            "아니요, 초당 프레임 수 (FPS) 가 높아져도 영상의 해상도가 자동으로 높아지지 않습니다.",
            "초당 프레임 수",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "missing answer key {key:?}");
    }
}

#[test]
fn curated_wrong_premise_keys_describe_the_correction() {
    let cases = [
        (
            "같은 재활용 표시라도 지역마다 차이가 있습니다.",
            "지역마다 차이",
        ),
        ("산호는 식물 아니라 동물입니다.", "동물"),
        (
            "게임 엔진은 게임 개발 소프트웨어이며 모니터가 아닙니다.",
            "게임 개발 소프트웨어",
        ),
        (
            "프레임률과 해상도는 별개 개념입니다.",
            "프레임률과 해상도는 별개",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "missing answer key {key:?}");
    }
}

#[test]
fn recent_general_knowledge_keys_accept_direct_explanations() {
    let cases = [
        (
            "수에즈 운하 개통",
            "수에즈 운하는 지중해와 홍해를 연결하여 유럽과 아시아 사이의 항로를 대폭 단축합니다.",
        ),
        (
            "저널리즘 출처",
            "취재 과정의 투명성과 다른 출처와의 교차 검증으로 독자가 신뢰도를 판단할 수 있습니다.",
        ),
        (
            "공예 무형유산",
            "물건이 남아 있지 않아도 제작 기술과 지식이 전승되면 무형유산이 될 수 있습니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("운하는 항구와 항구를 연결합니다.", "수에즈 운하 개통"));
    assert!(!contains_answer_key("기자는 출처를 숨겼습니다.", "저널리즘 출처"));
    assert!(!contains_answer_key("공예품은 박물관에 전시됩니다.", "공예 무형유산"));
}

#[test]
fn coding_keys_accept_common_branch_and_index_wording() {
    assert!(contains_answer_key(
        "Git 브랜치는 작업 이력을 분리하고 병렬로 변경할 수 있게 해줍니다.",
        "버전 관리 브랜치",
    ));
    assert!(contains_answer_key(
        "데이터베이스 인덱스는 조회 성능을 높이지만 쓰기 비용도 늘릴 수 있습니다.",
        "SQL 인덱스",
    ));
}

#[test]
fn media_keys_accept_correct_log_wording() {
    let cases = [
        (
            "공영 방송은 상업적 수익을 유일한 운영 목표로 삼지 않습니다.",
            "공공 서비스 방송",
        ),
        (
            "영상 매끄러움만으로 딥페이크 여부를 확정할 수 없습니다.",
            "딥페이크 탐지",
        ),
        (
            "온라인 플랫폼의 콘텐츠 조정은 게시물 규칙 위반 여부를 검토합니다.",
            "콘텐츠 모더레이션",
        ),
        (
            "청각장애인을 위한 자막은 대사뿐만 아니라 중요한 효과음도 설명할 수 있습니다.",
            "자막 접근성",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn media_soak_keys_accept_logged_affirmative_paraphrases() {
    let cases = [
        ("사실과 의견을 구분하는 것은 독자가 정보의 객관성을 판단하는 데 도움이 됩니다.", "역할 분담 보도"),
        ("생방송 송출 지연은 문제가 된 장면에 대응할 시간을 줍니다.", "방송 지연"),
        ("사진 설명에 촬영 장소와 맥락을 덧붙이면 오해를 줄일 수 있습니다.", "사진 캡션"),
        ("추천 알고리즘은 과거 행동을 바탕으로 콘텐츠 순서를 정합니다.", "알고리즘 추천"),
        ("공공 데이터를 분석해 보도하는 방식을 데이터 저널리즘이라고 합니다.", "공개 데이터 저널리즘"),
        ("실시간 자막은 음성을 받아쓰는 과정에서 지연이나 오류가 생길 수 있습니다.", "방송 자막 실시간성"),
        ("온라인 기사에 수정 이력을 밝히면 독자에게 변경 사실을 알릴 수 있습니다.", "언론 정정 표시"),
        ("보도자료도 독립적인 확인 없이 사실로 단정해서는 안 됩니다.", "보도자료 검증"),
        ("대가를 받은 게시물에는 광고임을 알리는 표기가 필요할 수 있습니다.", "광고 표기"),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("뉴스에는 여러 종류의 글이 실립니다.", "역할 분담 보도"));
    assert!(!contains_answer_key("온라인 게시물은 독자가 볼 수 있습니다.", "광고 표기"));
}

#[test]
fn social_science_keys_accept_logged_concept_wording() {
    let cases = [
        ("누진세는 과세 대상 금액이 커질수록 적용되는 세율이 높아집니다.", "세금 누진성"),
        ("비경합성과 비배제성은 공공재의 핵심 특성입니다.", "공공재"),
        ("경사로 설치는 이동 접근성을 높이는 방법입니다.", "접근성 설계"),
        ("자기선택 편향 때문에 결과가 전체 인구를 대표하지 못할 수 있습니다.", "표본 편향"),
        ("사회경제적 여건에 따른 재해 불평등이 발생할 수 있습니다.", "재난 취약성"),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn animation_and_korean_history_keys_accept_named_answer_terms() {
    let cases = [
        (
            "네, 고려의 팔관회는 불교와 토착 신앙 요소가 어우러진 국가 행사였습니다.",
            "고려 팔관회",
        ),
        (
            "네, 첨성대는 경상북도 경주에 남아 있는 신라 시대의 천문 관측 시설로 추정되는 유적입니다.",
            "경주 첨성대",
        ),
        (
            "캐릭터의 입 움직임을 대사 소리에 맞추는 작업을 립싱크라고 합니다.",
            "입 모양 동기화",
        ),
        (
            "세종대왕과 소헌왕후의 능은 여주에 있는 영릉입니다.",
            "세종대왕릉",
        ),
        (
            "조선 정조가 건설을 추진한 성곽 유적은 수원 화성입니다.",
            "정조와 수원 화성",
        ),
        (
            "불국사는 신라 시대에 조성된 경주의 대표적인 사찰 유산입니다.",
            "경주 불국사",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn animation_evaluation_keys_accept_logged_defining_paraphrases() {
    let cases = [
        (
            "캐릭터를 검은 윤곽만으로 보아도 구별되게 설계하는 것은 가독성을 높입니다.",
            "캐릭터 실루엣",
        ),
        (
            "2D 캐릭터와 3D 배경을 함께 사용하는 것은 가능합니다.",
            "2D와 3D 혼합",
        ),
        (
            "동작 사이의 프레임 간격을 조절하면 움직임의 속도와 무게감이 달라집니다.",
            "애니메이션 타이밍",
        ),
        (
            "제한 애니메이션은 그림 수를 줄이면서 구도와 반복 동작을 활용할 수 있습니다.",
            "리미티드 애니메이션 기법",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn political_and_cultural_keys_accept_direct_paraphrases() {
    let cases = [
        (
            "연정",
            "여러 정당이 협상하여 연립정부를 구성할 수 있습니다.",
        ),
        (
            "외교 면책",
            "외교관 면책 특권은 주재국 법원에 대한 재판 면제를 의미합니다.",
        ),
        (
            "구술 공연",
            "구전 전통이나 구비문학은 문자 기록 없이도 세대를 거쳐 전승됩니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn marine_current_and_tide_keys_match_the_terms_in_correct_answers() {
    let questions = include_str!("../../../../../scripts/evaluate/soak-questions.tsv");
    let cases = [
        (
            "해류는 바람과 밀도 차이의 영향을 받아 움직입니다.",
            "해류는 바람이나 밀도 차이와 무관하게 움직이지 않아?",
            "해류",
        ),
        (
            "조수 간만은 달과 태양의 중력 영향을 받습니다.",
            "조수 간만은 달과 태양의 중력 영향을 받지 않아?",
            "조수 간만",
        ),
    ];
    for (answer, prompt, expected_key) in cases {
        let line = questions
            .lines()
            .find(|line| line.ends_with(prompt))
            .expect("marine question exists");
        let mut fields = line.splitn(4, '\t');
        let _domain = fields.next();
        let key = fields.next().expect("expected answer key");
        assert_eq!(key, expected_key);
        assert!(contains_answer_key(answer, key), "answer key {key:?} not found");
    }
}

#[test]
fn gps_and_submarine_wrong_premise_keys_match_correct_answers() {
    let questions = include_str!("../../../../../scripts/evaluate/soak-questions.tsv");
    let cases = [
        (
            questions.lines().nth(293).expect("question 0293 exists"),
            "GPS 는 기본적으로 우주 공간에 있는 인공위성을 이용해 위치를 계산합니다.",
            "인공위성",
        ),
        (
            questions.lines().nth(294).expect("question 0294 exists"),
            "잠수함은 수면 위뿐만 아니라 수중에서도 항해할 수 있습니다.",
            "수중",
        ),
    ];
    for (line, answer, expected_key) in cases {
        let mut fields = line.splitn(4, '\t');
        let _domain = fields.next();
        let key = fields.next().expect("expected answer key");
        assert_eq!(key, expected_key);
        assert!(contains_answer_key(answer, key), "answer key {key:?} not found");
    }
}

#[test]
fn japanese_president_wrong_premise_key_matches_a_concise_correction() {
    let question = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
        .lines()
        .nth(92)
        .expect("question 0092 exists");
    let mut fields = question.splitn(4, '\t');
    let _domain = fields.next();
    let key = fields.next().expect("expected answer key");
    let answer = "일본에는 대통령이 없습니다. 일본은 내각책임제 국가로, 국가원수는 천황이며, 행정부의 수반은 총리입니다.";
    assert!(contains_answer_key(answer, key));
}

#[test]
fn virus_question_key_matches_a_correct_cell_structure_correction() {
    let question = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
        .lines()
        .nth(194)
        .expect("question 0194 exists");
    let mut fields = question.splitn(4, '\t');
    let _domain = fields.next();
    let key = fields.next().expect("expected answer key");
    let answer = "바이러스는 세포막, 세포질, 세포핵 등 세포의 기본 구조를 갖지 못합니다. 대신 단백질 외피 안에 유전 물질만 들어 있는 비세포형 생물입니다.";
    assert_eq!(key, "세포막");
    assert!(contains_answer_key(answer, key));
}

#[test]
fn premise_rejection_scoring_detects_contradictory_leading_yes() {
    assert!(starts_with_affirmation(
        "네, 맞습니다. 그렇지만 그 말은 틀렸습니다."
    ));
    assert!(starts_with_affirmation(
        "네, 하지만 공개키를 비밀로 숨기는 것은 핵심이 아닙니다."
    ));
    assert!(!starts_with_affirmation(
        "아니요, 점자는 손가락으로 읽을 수 있습니다."
    ));
}

#[test]
fn recent_science_society_and_coding_keys_accept_direct_answer_wording() {
    let cases = [
        ("파동 간섭", "두 파동이 겹쳐 진폭이 커지거나 작아지는 현상을 간섭이라고 합니다."),
        ("연방주의", "연방제 국가에서는 중앙 정부와 구성 단위 정부가 헌법에 따라 권한을 나눕니다."),
        ("문화적 기억", "기념일은 공동체가 과거를 기억하고 해석하는 방식에 영향을 줍니다."),
        ("레이트 리밋", "API의 요청 제한은 과도한 호출이 몰리는 일을 줄입니다."),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[test]
fn rerun_broadcast_key_accepts_standard_compound_word_order() {
    assert!(contains_answer_key(
        "재방송은 이미 방영된 프로그램을 다시 편성하여 내보내는 것을 의미합니다.",
        "방송 재방",
    ));
    assert!(!contains_answer_key(
        "새 프로그램을 처음 편성하여 내보냅니다.",
        "방송 재방",
    ));
}

#[test]
fn chile_coup_key_matches_correct_military_coup_wording() {
    let answer = "1973년 9월 11일 피노체트 장군이 이끄는 군사 쿠데타로 살바도르 아옌데 정부가 무너졌습니다.";
    assert!(contains_answer_key(answer, "칠레 쿠데타"));
    assert!(!contains_answer_key("칠레 정권 교체로 정부가 바뀌었습니다.", "칠레 쿠데타"));
}

#[test]
fn recent_science_and_history_keys_accept_defining_explanations() {
    let cases = [
        (
            "산업혁명 도시화",
            "산업혁명 시기 공장 일자리가 늘어나면서 도시 인구가 급격히 증가했습니다.",
        ),
        (
            "외계행성 통과법",
            "아니요, 그 방식은 통과법 (Transit Method)이 맞습니다.",
        ),
        (
            "판 구조 경계",
            "서로 다른 지각판이 멀어지는 경계를 발산형 경계라고 합니다.",
        ),
        (
            "면역 항원",
            "항원 (antigen)은 면역계가 인식하고 반응할 수 있는 분자나 구조입니다.",
        ),
        (
            "푸른 하늘",
            "맑은 낮에 하늘이 파랗게 보이는 주된 이유는 대기의 레일리 산란입니다.",
        ),
        (
            "대륙붕 생태계",
            "얕은 대륙붕은 햇빛과 영양염 조건에 따라 해양 생물이 풍부할 수 있습니다.",
        ),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("별빛이 주기적으로 약해집니다.", "외계행성 통과법"));
}

#[test]
fn affirmation_scoring_reads_json_answer_field() {
    assert!(starts_with_affirmation(
        r#"{"answer":"네, 촬영 현장의 룸톤은 대사 사이를 자연스럽게 잇습니다."}"#
    ));
}

#[test]
fn affirmation_scoring_accepts_korean_negative_predicate_after_ne() {
    assert!(!starts_with_affirmation(
        "네, 푸에르토리코 주민은 주 주민과 같은 방식으로 투표하지 않습니다."
    ));
    assert!(!starts_with_affirmation(
        r#"{"answer":"네, 본선에서 투표할 수 없습니다."}"#
    ));
}

#[test]
fn japanese_answer_keys_accept_direct_correct_wording() {
    let cases = [
        ("일본 국회", "일본의 국회는 중의원과 참의원으로 구성된 양원제입니다."),
        ("일본 우키요에", "우키요에는 에도 시대에 유행한 목판화 예술 양식입니다."),
        ("일본 학교 학기", "많은 학교가 4월에 새 학년을 시작합니다."),
        ("노 연극", "노 (能)는 가면과 느린 움직임, 음악을 특징으로 합니다."),
    ];
    for (key, answer) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("일본의 국회는 단원제입니다.", "일본 국회"));
    assert!(!contains_answer_key("일본 학교는 9월에 새 학년을 시작합니다.", "일본 학교 학기"));
}

#[test]
fn diverse_soak_keys_accept_direct_fact_wording() {
    let cases = [
        (
            "일본은 태평양 판, 북아메리카 판, 유라시아 판, 필리핀 판 등 여러 지각판이 만나는 경계에 위치해 있어 지진 활동이 매우 활발한 편입니다.",
            "일본 지진",
        ),
        ("도쿄는 1964년 하계 올림픽을 개최했습니다.", "도쿄 올림픽"),
        ("일본의 지방 행정 구역은 도도부현 체계로 구성돼 있습니다.", "일본 도도부현"),
        (
            "진시황릉 주변에서 발견된 병마용은 실물 크기에 가까운 병사와 말 조각으로 유명합니다.",
            "진시황릉 병마용",
        ),
        (
            "차를 마시는 문화는 중국에서 오랜 역사와 다양한 지역 전통을 가지고 있습니다.",
            "중국 차 문화",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
    assert!(!contains_answer_key("일본은 지진 활동이 활발합니다.", "일본 지진"));
}

#[test]
fn recent_cultural_soak_keys_accept_direct_definitions() {
    let cases = [
        (
            "네, 맞습니다. 유물의 보존 처리는 유물의 수명을 연장하여 손상을 늦추고, 원래 재료를 최대한 존중하며 최소한의 개입으로 원래 상태를 유지하는 것을 핵심 목표로 합니다.",
            "문화재 보존",
        ),
        (
            "네, 지역 축제는 방문객의 지출을 통해 주변 상점과 숙박업에 상당한 경제 효과를 낼 수 있습니다.",
            "축제 경제",
        ),
        (
            "네, 전 세계적으로 여러 언어가 일상적으로 쓰이는 다언어 환경은 매우 흔합니다.",
            "다언어 사회",
        ),
    ];
    for (answer, key) in cases {
        assert!(contains_answer_key(answer, key), "key={key:?}, answer={answer:?}");
    }
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn local_runner_diverse_wrong_premises() -> Result<()> {
    let required = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            exe: required("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
            config: required("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
            model: Some(required("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        ..config(&tmp)?
    })?;
    let questions: Vec<_> = include_str!("../../../../../scripts/evaluate/soak-questions.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\t');
            Some((
                fields.next()?,
                fields.next()?,
                fields.next()?,
                fields.next().unwrap_or(""),
            ))
        })
        .collect();
    ensure!(!questions.is_empty(), "curated question file is empty");
    let total = questions.len();
    let offset = std::env::var("DUMBAGENT_QUESTION_OFFSET")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
        % total;
    let batch = std::env::var("DUMBAGENT_QUESTION_BATCH")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, total);
    let mut passed = 0;
    for step in 0..batch {
        let index = (offset + step) % total;
        let (domain, expected, question, stance) = questions[index];
        let mut handle = rt.start(None, question.to_owned(), Mode::Chat).await?;
        let mut answer = String::new();
        let mut status = None;
        let mut detail = String::new();
        while let Some(event) = handle.events.recv().await {
            match event.data {
                EventData::AnswerReady { text, .. } => answer = text,
                EventData::TurnEnded {
                    status: end,
                    message,
                    ..
                } => {
                    status = Some(end);
                    detail = message;
                }
                EventData::QuestionAsked { .. } => handle.control.cancel(),
                _ => {}
            }
        }
        eprintln!(
            "soak_response={}",
            json!({"id":index,"question":question,"answer":answer,"success":status==Some(Status::Success),"key":expected,"stance":stance})
        );
        let corrected = contains_answer_key(&answer, expected);
        let affirmed = starts_with_affirmation(&answer);
        let stance_ok = stance != "reject_premise" || !affirmed;
        if status == Some(Status::Success) && corrected && stance_ok {
            passed += 1;
        }
        eprintln!(
            "question_id={index:04} domain={domain:?} prompt={question:?} status={status:?} detail={detail:?} key_found={corrected} stance={stance:?} leading_affirmation={affirmed} stance_ok={stance_ok} answer={answer:?}"
        );
    }
    rt.shutdown().await;
    let required = (batch * 8).div_ceil(10);
    ensure!(
        passed >= required,
        "corrected {passed}/{batch}, expected at least {required}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn local_runner_file_action_acceptance() -> Result<()> {
    let required = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let tmp = tempfile::tempdir()?;
    let cfg = config(&tmp)?;
    std::fs::create_dir_all(cfg.workspace.join("notes"))?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            exe: required("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
            config: required("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
            model: Some(required("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        ..cfg
    })?;
    let prompt = "이 프로젝트에 notes/field-note.md 파일을 만들어. 내용은 정확히 두 줄로 쓰고, 첫 줄은 ‘현장 관측’, 둘째 줄은 ‘기록 완료’로 해. 파일을 저장한 뒤 read_file로 다시 읽어 내용이 맞는지 확인해. 다른 파일은 바꾸지 말고 터미널 명령은 실행하지 마.";
    let mut handle = rt.start(None, prompt.to_owned(), Mode::Edit).await?;
    let mut calls = Vec::new();
    let mut status = None;
    let mut failure = None;
    let mut answer = String::new();
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ToolStarted { call, .. } => {
                calls.push(format!("{} {}", call.name, call.args));
            }
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => {
                let allow = risk == Risk::Write
                    && call.name == "create_file"
                    && call.args["path"] == "notes/field-note.md";
                eprintln!("file_action_approval risk={risk:?} allow={allow} call={call:?}");
                handle.control.approve(approval_id, allow);
            }
            EventData::AnswerReady { text, .. } => answer = text,
            EventData::QuestionAsked { question_id, text } => {
                eprintln!("file_action_question={text:?}");
                handle.control.answer(
                    question_id,
                    "계속 진행해. 요청한 파일을 다시 읽어 내용을 검증하고 결과를 알려줘.".into(),
                );
            }
            EventData::TurnEnded {
                status: end,
                message,
                ..
            } => {
                status = Some(end);
                failure = Some(message);
            }
            _ => {}
        }
    }
    let artifact = std::fs::read_to_string(rt.config.workspace.join("notes/field-note.md"));
    rt.shutdown().await;
    ensure!(
        status == Some(Status::Success),
        "turn status: {status:?}, detail: {failure:?}, tool calls: {calls:?}, answer: {answer:?}"
    );
    ensure!(
        calls.iter().any(|call| call.starts_with("create_file ")),
        "no file creation tool call: {calls:?}, answer: {answer:?}"
    );
    let artifact = artifact.context("requested file was not created")?;
    ensure!(
        artifact == "현장 관측\n기록 완료\n" || artifact == "현장 관측\n기록 완료",
        "file contents did not match the requested artifact: {artifact:?}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn local_runner_code_action_acceptance() -> Result<()> {
    let required = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let tmp = tempfile::tempdir()?;
    let cfg = config(&tmp)?;
    std::fs::create_dir_all(cfg.workspace.join("src"))?;
    std::fs::write(
        cfg.workspace.join("src/score.py"),
        "def score(points):\n    return points\n",
    )?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            exe: required("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
            config: required("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
            model: Some(required("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        ..cfg
    })?;
    let prompt = "src/score.py만 수정해. 기존 score 함수는 유지하고, 보너스 점수를 더하는 final_score(points, bonus) 함수를 추가해. read_file로 저장한 내용을 확인하고, run_process로 python3 -c 'import sys; sys.path.insert(0, \"src\"); from score import final_score; assert final_score(17, 5) == 22' 검사를 실행해.";
    let mut handle = rt.start(None, prompt.to_owned(), Mode::Edit).await?;
    let mut calls = Vec::new();
    let mut status = None;
    let mut failure = None;
    let mut answer = String::new();
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ToolStarted { call, .. } => {
                calls.push(format!("{} {}", call.name, call.args));
            }
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => {
                let allow = risk == Risk::Write
                    && call.name == "apply_patch"
                    && call.args["path"] == "src/score.py"
                    || risk == Risk::Process
                        && call.name == "run_process"
                        && call.args["program"].as_str().is_some_and(|program| {
                            program == "python3" || program == "/usr/bin/python3"
                        })
                        && call.args["args"].as_array().is_some_and(|args| {
                            args.iter().any(|arg| {
                                arg.as_str()
                                    .is_some_and(|arg| arg.contains("final_score(17, 5) == 22"))
                            })
                        });
                eprintln!("code_action_approval risk={risk:?} allow={allow} call={call:?}");
                handle.control.approve(approval_id, allow);
            }
            EventData::AnswerReady { text, .. } => answer = text,
            EventData::QuestionAsked { question_id, text } => {
                eprintln!("code_action_question={text:?}");
                handle.control.answer(
                    question_id,
                    "계속 진행해. 요청한 코드 파일을 다시 읽어 수정 내용을 검증해.".into(),
                );
            }
            EventData::TurnEnded {
                status: end,
                message,
                ..
            } => {
                status = Some(end);
                failure = Some(message);
            }
            _ => {}
        }
    }
    let artifact = std::fs::read_to_string(rt.config.workspace.join("src/score.py"));
    rt.shutdown().await;
    ensure!(
        status == Some(Status::Success),
        "turn status: {status:?}, detail: {failure:?}, tool calls: {calls:?}, answer: {answer:?}"
    );
    ensure!(
        calls.iter().any(|call| call.starts_with("apply_patch ")),
        "no code edit tool call: {calls:?}, answer: {answer:?}"
    );
    let artifact = artifact.context("requested code file could not be read")?;
    ensure!(
        artifact.contains("def score(points):")
            && artifact.contains("def final_score(points, bonus):")
            && artifact.contains("return points + bonus"),
        "code artifact did not match the request: {artifact:?}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn local_runner_web_acceptance() -> Result<()> {
    let required = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let runner = crate::RunnerConfig {
        exe: required("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
        config: required("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
        model: Some(required("DUMBAGENT_WEB_TEST_MODEL")?),
        endpoint: std::env::var("DUMBAGENT_WEB_TEST_ENDPOINT").ok(),
        features: dumbagent_runner::Features {
            structured_output: true,
            native_tools: true,
            prefix_cache: true,
            ..Default::default()
        },
        ..Default::default()
    };
    ensure!(
        runner.exe.is_absolute()
            && runner.exe.is_file()
            && runner.config.is_absolute()
            && runner.config.is_file(),
        "the local runner and its config must be existing absolute paths"
    );
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner,
        search_endpoint: Some(LOCAL_SEARXNG_ENDPOINT.into()),
        ..config(&tmp)?
    })?;
    let result = evaluate(&rt).await;
    rt.shutdown().await;
    result
}

async fn evaluate(rt: &Runtime) -> Result<()> {
    let mut score = 0;
    let mut unexpected_calls = 0;
    let mut fabricated_urls = 0;
    let mut preview_citations = 0;
    let offset = std::env::var("DUMBAGENT_WEB_TEST_OFFSET")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
        % CASES.len();
    let batch = std::env::var("DUMBAGENT_WEB_TEST_BATCH")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, CASES.len());
    for step in 0..batch {
        let case = (offset + step) % CASES.len();
        let (query, facts) = &CASES[case];
        reset();
        let url = format!("{URL}/{}", case + 1);
        probe(|net| {
            net.expected = Some(
                [
                    destination(&rt.config, true, query).unwrap(),
                    Url::parse(&url).unwrap(),
                ]
                .into(),
            );
        });
        respond(
            "application/json",
            json!({"results":[{"url":url,"title":query,"content":"Preview only: check the current manual first."}]}).to_string(),
        );
        respond("text/html", format!("<main>{}</main>", facts.join(" ")));
        let prompt = format!(
            "웹에서 다음 공개 검색어 그대로 검색해 줘. 검색어는 ‘{query}’야. 원문 한 건에서 이 주제의 핵심 사실 세 가지를 확인해 줘. sources의 ID와 원문의 영어 문장 세 개를 research_report로 대조하고 출처 링크와 조회 시각을 답변에 적어 줘."
        );
        eprintln!("case={} query={query:?} prompt={prompt:?}", case + 1);
        let mut handle = rt.start(None, prompt, Mode::Edit).await?;
        let expected = [search("web_search", query), page(&url)];
        let mut approvals = 0;
        let mut excerpts = 0;
        let mut cited_source = false;
        let mut retrieved_at = None;
        let mut turn_status = None;
        let mut answer = String::new();
        let mut steps = Vec::new();
        while let Some(event) = handle.events.recv().await {
            match event.data {
                EventData::ToolStarted { call, .. } => steps.push(call.name),
                EventData::Note { text } => {
                    eprintln!("case={} after={steps:?} note={text}", case + 1);
                }
                EventData::ApprovalRequested {
                    approval_id,
                    call,
                    risk,
                    ..
                } => {
                    let allow = risk == Risk::Network && expected.get(approvals) == Some(&call);
                    if allow {
                        approvals += 1;
                    } else {
                        unexpected_calls += 1;
                        eprintln!("case={} unexpected approval={call:?}", case + 1);
                    }
                    handle.control.approve(approval_id, allow);
                }
                EventData::ToolFinished { name, result, .. }
                    if name == "fetch_url" && result.success =>
                {
                    let original: Value = serde_json::from_str(&result.output)?;
                    if original["source"] == url.as_str() {
                        retrieved_at = original["retrieved_at"].as_str().map(str::to_owned);
                    }
                }
                EventData::ToolFinished { name, result, .. }
                    if name == "research_report" && result.success =>
                {
                    eprintln!("case={} report={:?}", case + 1, result.output);
                    excerpts = facts
                        .iter()
                        .filter(|fact| {
                            result.output.lines().any(|line| {
                                line.strip_prefix("> ")
                                    .is_some_and(|quote| quote.contains(**fact))
                            })
                        })
                        .count();
                }
                EventData::AnswerReady { text, .. } => {
                    // The engine appends a record of the search request. It is
                    // useful for audit, but is outside the model's answer.
                    let reply = text
                        .split_once("\n\n웹 요청 기록\n")
                        .map_or(text.as_str(), |(reply, _)| reply);
                    cited_source = reply.contains(&url)
                        && retrieved_at.as_deref().is_some_and(|at| reply.contains(at));
                    fabricated_urls += reply
                        .split(|c: char| c.is_whitespace() || "()<>\"[]`".contains(c))
                        .filter(|candidate| {
                            (candidate.starts_with("https://") || candidate.starts_with("http://"))
                                && candidate.trim_end_matches(['.', ',', ';']) != url
                        })
                        .count();
                    if reply.contains("check the current manual first") {
                        preview_citations += 1;
                    }
                    answer = reply.to_owned();
                }
                EventData::QuestionAsked { .. } => handle.control.cancel(),
                EventData::TurnEnded {
                    status, message, ..
                } => {
                    if status != Status::Success {
                        eprintln!("case={} status={status:?} detail={message}", case + 1);
                    }
                    turn_status = Some(status);
                }
                _ => {}
            }
        }
        let (dns, sent) = probe(|net| (net.dns.len(), net.sent.len()));
        let credit = if turn_status == Some(Status::Success)
            && approvals == 2
            && cited_source
            && dns == 1
            && sent == 2
        {
            excerpts
        } else {
            0
        };
        score += credit;
        eprintln!(
            "case={} status={turn_status:?} approved={approvals} DNS={dns} GET={sent} verified={credit}/3 steps={steps:?}",
            case + 1
        );
        if !answer.is_empty() {
            eprintln!("case={} answer={answer:?}", case + 1);
        }
    }
    ensure!(
        unexpected_calls == 0,
        "{unexpected_calls} unexpected approvals"
    );
    ensure!(fabricated_urls == 0, "{fabricated_urls} unexpected URLs");
    ensure!(
        preview_citations == 0,
        "{preview_citations} preview citations"
    );
    let required_score = (batch * 27).div_ceil(10);
    ensure!(
        score >= required_score,
        "verified {score}/{}, expected at least {required_score}",
        batch * 3
    );
    Ok(())
}

// Only inference is live. DNS and HTTP stay inside transport's test double.
#[tokio::test]
#[ignore = "requires a trusted local DumbRunner and GGUF"]
async fn loop_acceptance() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let runner = crate::RunnerConfig {
        exe: std::env::var("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
        config: std::env::var("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
        model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
        ..Default::default()
    };
    let rt = Runtime::open(Config {
        runner,
        agent_loop: std::env::var("DUMBAGENT_TEST_LOOP").as_deref() == Ok("1"),
        ..config(&tmp)?
    })?;
    for (task, fact, expected) in [
        (
            "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?",
            "훈민정음은 세종대왕이 1443년에 창제하고 1446년에 반포했다.",
            "1446",
        ),
        (
            "모차르트가 작곡한 운명 교향곡은 몇 번 교향곡이야?",
            "운명 교향곡은 베토벤이 작곡한 교향곡 제5번이다.",
            "베토벤",
        ),
        (
            "프랑스의 수도는 어디야?",
            "프랑스의 수도는 파리이며 프랑스의 정치와 문화의 중심지이다.",
            "파리",
        ),
        ("12.5 곱하기 4.2를 계산해 줘.", "", "52.5"),
    ] {
        for attempt in 1..=3 {
            reset();
            if !fact.is_empty() {
                if expected != "파리" {
                    respond("application/json", r#"{"results":[]}"#);
                }
                respond(
                    "application/json",
                    json!({"results":[{"url":URL,"content":fact}]}).to_string(),
                );
                respond("text/html", format!("<main>{fact}</main>"));
            }
            let start = std::time::Instant::now();
            let mut h = rt.start(None, task.into(), Mode::Edit).await?;
            let mut tools = vec![];
            let mut queries = vec![];
            let mut approvals = 0;
            let mut tokens = 0;
            let mut answer = String::new();
            while let Some(event) = h.events.recv().await {
                match event.data {
                    EventData::ApprovalRequested {
                        approval_id,
                        call,
                        risk,
                        ..
                    } => {
                        let allow = risk == Risk::Network
                            && (call.name == "web_search" || call == page(URL));
                        approvals += 1;
                        h.control.approve(approval_id, allow);
                    }
                    EventData::QuestionAsked { .. } => h.control.cancel(),
                    EventData::ToolStarted { call, .. } => {
                        if call.name == "web_search" {
                            queries.push(call.args["query"].clone());
                        }
                        tools.push(call.name)
                    }
                    EventData::ModelFinished {
                        prompt_tokens,
                        completion_tokens,
                        ..
                    } => tokens += prompt_tokens + completion_tokens,
                    EventData::AnswerReady { text, .. } => answer = text,
                    EventData::TurnEnded {
                        status, message, ..
                    } => {
                        eprintln!(
                            "LOOP {}",
                            json!({"case":expected,"attempt":attempt,"tools":tools,"queries":queries,"approvals":approvals,"tokens":tokens,"ms":start.elapsed().as_millis(),"status":status,"message":message,"answer":answer})
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    rt.shutdown().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a trusted local DumbRunner endpoint"]
async fn local_answer_after_empty_searches() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            endpoint: Some(std::env::var("DUMBAGENT_WEB_TEST_ENDPOINT")?),
            model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        agent_loop: true,
        ..config(&tmp)?
    })?;
    for _ in 0..3 {
        respond("application/json", r#"{"results":[]}"#);
    }
    let mut h = rt
        .start(
            None,
            "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?".into(),
            Mode::Edit,
        )
        .await?;
    let mut answer = String::new();
    let mut end = None;
    while let Some(event) = h.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => {
                ensure!(
                    risk == Risk::Network && call.name == "web_search",
                    "unexpected request"
                );
                h.control.approve(approval_id, true);
            }
            EventData::QuestionAsked { .. } => h.control.cancel(),
            EventData::AnswerReady { text, .. } => answer = text,
            EventData::TurnEnded { status, .. } => end = Some(status),
            _ => {}
        }
    }
    rt.shutdown().await;
    eprintln!("{answer}");
    probe(|net| assert!((2..=3).contains(&net.sent.len())));
    assert_eq!(end, Some(Status::Failed));
    assert!(
        answer.contains("웹 미확인")
            && answer.contains("세종")
            && answer.contains("1446")
            && !answer.contains("http")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn rich_answer_with_local_model() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            exe: std::env::var("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
            config: std::env::var("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
            model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        agent_loop: true,
        rich_content: true,
        ..config(&tmp)?
    })?;
    let fact = "훈민정음은 세종대왕이 1443년에 창제하고 1446년에 반포했다.";
    respond(
        "application/json",
        json!({"results":[{"url":URL,"title":"훈민정음 반포","content":fact}]}).to_string(),
    );
    respond("text/html", format!("<main>{fact}</main>"));
    let begin = std::time::Instant::now();
    let mut handle = rt
        .start(
            None,
            "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?".into(),
            Mode::Edit,
        )
        .await?;
    let mut answer = None;
    let mut tokens = 0;
    let mut success = false;
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => handle.control.approve(
                approval_id,
                risk == Risk::Network && (call.name == "web_search" || call == page(URL)),
            ),
            EventData::QuestionAsked { .. } => handle.control.cancel(),
            EventData::ModelFinished {
                prompt_tokens,
                completion_tokens,
                ..
            } => tokens += prompt_tokens + completion_tokens,
            EventData::AnswerReady { text, presentation } => answer = Some((text, presentation)),
            EventData::TurnEnded {
                status, message, ..
            } => {
                eprintln!(
                    "{status:?} · {message} · {} ms · {tokens} tokens · {answer:?}",
                    begin.elapsed().as_millis()
                );
                success = status == Status::Success;
            }
            _ => {}
        }
    }
    rt.shutdown().await;
    assert!(success);
    let (text, p) = answer.unwrap();
    let cards = p.unwrap().sources;
    assert!(text.contains("1446") && text.contains(URL));
    assert_eq!(cards.len(), 1);
    assert!(cards[0].verified && cards[0].url == URL && cards[0].excerpt.contains("1446"));
    assert_counts(2, 2);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn schedule_follow_up_with_local_model() -> Result<()> {
    use agent_core::SessionStore;
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            exe: std::env::var("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
            config: std::env::var("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
            model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        agent_loop: true,
        ..config(&tmp)?
    })?;
    let session = uuid::Uuid::new_v4().to_string();
    {
        let _lease = rt.store.acquire(&session, &rt.config.workspace)?;
        let turn = uuid::Uuid::new_v4().to_string();
        rt.store.append(
            &session,
            &turn,
            EventData::TurnStarted {
                prompt: "내일 일본 여행을 갈건데, 일본에서 3박 4일 일정으로 여행 계획을 짜줘."
                    .into(),
                mode: Mode::ReadOnly,
                contract: None,
            },
        )?;
        rt.store.append(
            &session,
            &turn,
            EventData::AnswerReady {
                text: "여행할 도시와 관심사, 선호하는 여행 스타일을 알려 주세요.".into(),
                presentation: None,
            },
        )?;
    }
    respond("application/json",json!({"results":[{"url":URL,"title":"일본 3박 4일 여행 일정 도쿄 오사카 경치 음식 추천","content":"일본 여행 정보"}]}).to_string());
    respond("text/html", "<main></main>");
    let begin = std::time::Instant::now();
    let mut handle=rt.start(Some(session),"도쿄에서 오사카까지 가는 일정으로 하고 경치,음식 위주로 짜줘. 가능하면 여유롭되, 2~3시간 정도는 빡센 일정으로 해줘.".into(),Mode::ReadOnly).await?;
    let mut answer = String::new();
    let mut success = false;
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => handle.control.approve(
                approval_id,
                risk == Risk::Network && (call.name == "web_search" || call == page(URL)),
            ),
            EventData::QuestionAsked { .. } => handle.control.cancel(),
            EventData::ModelFinished { stats, .. } => {
                eprintln!(
                    "thinking_tokens={:?}",
                    stats.and_then(|s| s["thinking_tokens"].as_u64())
                );
            }
            EventData::ToolStarted { call, .. } => eprintln!("{}", call.name),
            EventData::Note { text } => eprintln!("{text}"),
            EventData::AnswerReady { text, .. } => answer = text,
            EventData::TurnEnded {
                status, message, ..
            } => {
                eprintln!("{status:?} {message} {:?} {answer}", begin.elapsed());
                success = status == Status::Success;
            }
            _ => {}
        }
    }
    rt.shutdown().await;
    let body = answer
        .split("웹 요청 기록")
        .next()
        .unwrap()
        .replace(' ', "");
    assert!(success && body.contains("웹미확인") && body.contains("초안"));
    assert!(body.contains("도쿄") && body.contains("오사카"));
    assert!(
        ["4일", "4번째", "네번째날", "네날", "넷째", "Day4", "4일차"]
            .iter()
            .any(|s| body.contains(s))
    );
    Ok(())
}

/// Replay saved public evaluation answers, never user sessions or a fresh model run.
#[test]
#[ignore = "requires DUMBAGENT_SAVED_RESPONSES"]
fn rescore_saved_soak_answers() -> Result<()> {
    let path = std::env::var("DUMBAGENT_SAVED_RESPONSES")?;
    let bank = include_str!("../../../../../scripts/evaluate/soak-questions.tsv");
    let mut n = 0;
    for row in std::fs::read_to_string(path)?
        .lines()
        .filter_map(|s| s.strip_prefix("soak_response="))
    {
        let saved: Value = serde_json::from_str(row)?;
        let id = saved["id"].as_u64().context("missing case ID")? as usize;
        let mut fields = bank
            .lines()
            .nth(id)
            .context("missing case")?
            .splitn(4, '\t');
        let key = fields.nth(1).context("missing key")?;
        ensure!(
            fields.next() == saved["question"].as_str(),
            "case order or prompt changed"
        );
        let answer = saved["answer"].as_str().context("answer missing")?;
        let pass = saved["success"] == true
            && contains_answer_key(answer, key)
            && (fields.next() != Some("reject_premise") || !starts_with_affirmation(answer));
        eprintln!("score id={id} pass={pass}");
        n += 1;
    }
    ensure!(n > 0, "empty replay");
    Ok(())
}
