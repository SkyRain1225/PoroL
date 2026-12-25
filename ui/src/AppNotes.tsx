import { useEffect, useRef, useState } from 'react';
import bottomIcon from './assets/lanes/bottom.svg';
import jungleIcon from './assets/lanes/jungle.svg';
import midIcon from './assets/lanes/middle.svg';
import topIcon from './assets/lanes/top.svg';
import supportIcon from './assets/lanes/utility.svg';

// 공식 스킨 '포로를 탄 세주아니' 스플래시 (Data Dragon)
const poroSplash = 'https://ddragon.leagueoflegends.com/cdn/img/champion/splash/Sejuani_5.jpg';

// 릴리즈할 때마다 releases 맨 위에 새 버전을 추가한다. version은 앱 버전과 같게 쓴다.
const tags = { new: '신규', improved: '개선', changed: '변경', fixed: '수정' };
const previewIcons = {
  bell: 'M6 9a6 6 0 0 1 12 0c0 6 2.5 7 2.5 8h-17c0-1 2.5-2 2.5-8ZM10 20.5a2.2 2.2 0 0 0 4 0',
  home: 'M4 11l8-7 8 7v9h-5v-6H9v6H4z',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14ZM20 20l-4-4',
  users: 'M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7ZM3 20c0-3.5 2.500-6 6-6s6 2.500 6 6M16 4.500a3.500 3.500 0 0 1 0 6.500M18 14c2 .8 3 3 3 6',
  spark: 'M12 3l2.200 6.800L21 12l-6.800 2.200L12 21l-2.200-6.800L3 12l6.800-2.200z',
  refresh: 'M20 12a8 8 0 1 1-2.500-5.800L20 8.500M20 4v4.500h-4.500',
  swap: 'M4 8h14l-3-3M20 16H6l3 3',
  check: 'M5 13l4 4L19 7',
  download: 'M12 4v11M7 11l5 5 5-5M5 20h14',
  arrow: 'M4 12h15m-6-6 6 6-6 6',
  rune: 'm12 3 5 8-5 10-5-10 5-8Zm-8 8h16',
  spell: 'm13 3-8 11h6l-1 7 9-11h-6l1-7Z',
  item: 'M4 8h16v12H4zM4 12h16M9 8V5h6v3',
  memory: 'M3 5.5h18a1 1 0 0 1 1 1v2a1.5 1.5 0 0 0 0 3V15H2v-3.5a1.5 1.5 0 0 0 0-3v-2a1 1 0 0 1 1-1ZM6 8.5V12m4-3.5V12m4-3.5V12m4-3.5V12M3 15v3.5h18V15M6 15v3.5M9 15v3.5M12 15v3.5M15 15v3.5M18 15v3.5',
  windows: 'M4 5h7v6H4zm9 0h7v6h-7zm-9 8h7v6H4zm9 0h7v6h-7z',
};

// 항목 아래의 이동 버튼. 갈 수 있는 화면이 있는 항목에만 `go`를 단다.
const places = {
  home: '홈으로 가기', search: '전적 검색하러 가기', homeArt: '일러스트 고르러 가기', ingame: '인게임 정보 보기',
  rift: '협곡 티어표 보기', aram: '칼바람 티어표 보기', overlay: '오버레이 설정하러 가기', settings: '설정하러 가기', team: '팀 나누러 가기',
};
export type NotesPlace = keyof typeof places;

type Preview =
  | 'win' | 'build' | 'matchup' | 'search' | 'lanes' | 'notification'
  | 'home' | 'matches' | 'ingame' | 'history' | 'aram' | 'overlay' | 'improvements'
  | 'augments' | 'redetect' | 'bench' | 'fix'
  | 'settings' | 'select'
  | 'updater'
  | 'tiers' | 'apply' | 'tools' | 'tray' | 'memory';
type Section = { go?: NotesPlace; preview: Preview; title: string; tag: keyof typeof tags; text: string; items?: string[] };
type Release = { version: string; headline: string; date?: string; intro: string; sections: Section[] };

const releases: Release[] = [
  {
    version: '0.1.8',
    headline: '상대 챔피언 비교표와 더 부드러운 화면',
    date: '2026-12-26',
    intro: '0.1.8 패치에 오신 것을 환영합니다! 이번에는 빌드 탭의 상대 챔피언 비교를 표로 새로 만들고, 홈과 검색 화면의 움직임을 다듬었습니다.',
    sections: [
      {
        title: '상대 챔피언 비교표', tag: 'improved', preview: 'matchup',
        text: '빌드 탭의 상대 챔피언 비교를 표로 바꿨습니다. 항목 이름을 눌러 정렬할 수 있고, 표가 길면 박스 안에서 스크롤됩니다.',
        items: [
          '카운터·유리한 챔피언과 듀오 시너지의 게임수·승률 머리글에 정렬 화살표를 달았습니다. 지금 기준으로 정렬된 항목은 화살표가 밝게 표시됩니다.',
          '승률은 파란색과 빨간색, 시너지는 초록색과 회색으로 구분해 한눈에 보입니다.',
          '시너지 점수 열을 추가하고, 줄마다 배경색을 번갈아 넣어 읽기 쉽게 했습니다.',
          '라인 필터를 쓸 수 있고, 불러오는 동안에는 자리 표시가 나옵니다.',
          '시너지는 라인별 탭으로 나뉘며, 탭을 바꿀 때 부드럽게 전환됩니다.',
        ],
      },
      {
        title: '기타 애니메이션 수정', tag: 'improved', preview: 'improvements',
        text: '홈 화면과 검색 결과 없음 화면 등의 애니메이션을 다듬고, 자잘한 불편을 함께 고쳤습니다.',
      },
    ],
  },
  {
    version: '0.1.7',
    headline: '더 가벼워진 PoroL',
    date: '2026-12-18',
    intro: '백그라운드에서 메모리와 CPU 사용량을 줄였습니다.',
    sections: [
      {
        title: '백그라운드 대기 메모리 사용량 개선', tag: 'improved', preview: 'memory',
        text: 'PoroL 화면을 보여 주는 웹뷰는 이제 롤을 켜거나 PoroL 창을 직접 열 때 실행됩니다. 트레이에서 대기할 때는 웹뷰를 미리 실행하지 않아 메모리 사용량이 이전 버전보다 약 98% 줄었습니다.',
        items: [
          '롤이 꺼진 상태에서 PoroL 창을 트레이에 숨기면 3분 후 웹뷰도 종료됩니다. 다시 열면 홈 화면이 나옵니다.',
          '창을 숨기거나 최소화하면 애니메이션을 멈춰 CPU 사용량을 줄입니다.',
          '스킬 추천 오버레이는 게임 중에만 실행됩니다.',
        ],
      },
    ],
  },
  {
    version: '0.1.6',
    headline: '버그 수정 패치',
    date: '2026-12-17',
    intro: '0.1.6 패치에 오신 것을 환영합니다! 이번에는 사용 중 불편했던 부분을 바로잡았습니다.',
    sections: [
      {
        title: '버그 수정', tag: 'fixed', preview: 'fix',
        text: '아래 문제를 고쳤습니다.',
        items: [
          '빌드 탭의 상대 챔피언 비교에서 표본이 적은 상대가 잘못 표시되던 문제를 고쳤습니다.',
          '증강 선택 화면에서 일러스트가 밝은 카드가 있으면 등급 표시가 나오지 않던 문제를 고쳤습니다.',
          '능력치 모루 선택 화면에서는 증강 표시가 나타나지 않도록 했습니다.',
          '증강 설명이 선택 버튼을 가려도 등급 표시가 사라지지 않게 했습니다.',
        ],
      },
      {
        title: '인게임 정보 다듬기', go: 'ingame', tag: 'improved', preview: 'ingame',
        text: '점수 안내 말풍선을 작게 줄이고 기준을 한 줄로 정리했습니다. 챔피언 초상화에 마우스를 올리면 맞라인 상대와의 승률도 볼 수 있습니다.',
      },
    ],
  },
  {
    version: '0.1.5',
    headline: '더 보기 편해진 인게임 정보와 전적 검색',
    date: '2026-12-15',
    intro: '0.1.5 패치에 오신 것을 환영합니다! 이번에는 인게임 정보를 새로 다듬고, 전적과 홈 검색창을 읽기 편하게 정리했으며, 새 소식 알림을 마련했습니다.',
    sections: [
      {
        title: '새로워진 인게임 정보', go: 'ingame', tag: 'improved', preview: 'win',
        text: '두 팀의 예상 승률을 그래프 위 막대 하나로 비교할 수 있게 바꾸고, 선수 정보 배치를 다듬었습니다.',
        items: [
          '점수에 마우스를 올리면 맞라인 두 선수의 점수를 나란히 비교해 드립니다.',
          '선수 태그에 마우스를 올리면 태그의 기준을 알려 드립니다.',
          '주 라인 아이콘에 마우스를 올리면 라인 이름이 표시됩니다.',
          '닉네임 뒤 #태그는 회색으로 표시합니다.',
        ],
      },
      {
        title: '인게임 정보에서 바로 이동', tag: 'new', preview: 'build',
        text: '챔피언 초상화를 누르면 그 라인의 빌드 화면이 열립니다.',
        items: [
          '다른 소환사의 인게임 정보에서 전적 검색으로 넘어간 뒤 뒤로 가면, 보던 인게임 정보로 돌아옵니다.',
          '다른 소환사의 인게임 정보에서 뒤로 가면 전적 검색으로 돌아옵니다.',
        ],
      },
      {
        title: '홈 검색창 정리', tag: 'changed', preview: 'search',
        text: '검색창을 홈 오른쪽 위로 옮기고, 즐겨찾기와 최근 검색을 검색창과 한 상자로 묶었습니다.',
      },
      {
        title: '전적 라인 순 정렬', tag: 'improved', preview: 'lanes',
        text: '경기마다 팀원 순서가 달라 상대 라인을 찾기 번거로우셨나요? 이제 전적 목록과 상세 화면의 팀원을 탑, 정글, 미드, 원딜, 서폿 순으로 보여 드립니다.',
      },
      {
        title: '알림과 PoroL 패치노트', tag: 'new', preview: 'notification',
        text: '업데이트로 무엇이 달라졌는지 앱 안에서 확인하실 수 있도록 홈 오른쪽 위에 알림 버튼을 추가했습니다.',
        items: [
          '새 버전의 패치노트를 확인하기 전까지 빨간 표시가 남습니다.',
          '앱을 껐다 켜도 표시는 유지됩니다.',
        ],
      },
      {
        title: '그 밖의 개선', tag: 'improved', preview: 'improvements',
        text: '자잘하지만 편리한 변화도 함께 담았습니다.',
        items: [
          '아레나·칼바람·아수라장 티어표를 미리 불러 두어 화면을 열 때 더 빨리 나타납니다.',
          '티어표를 다시 불러오는 동안에도 이전 표가 남아 있어 화면이 번쩍이지 않습니다.',
          '챔피언 초상화가 부드럽게 나타나고, 불러오는 동안 표시되는 자리 표시도 실제 화면과 비슷하게 다듬었습니다.',
          '전적 검색에서 다른 소환사로 넘어가면 항상 맨 위에서 시작합니다.',
          '마우스를 올렸을 때 나오는 안내를 앱 안의 말풍선으로 통일했습니다.',
          '전적 목록에서 KDA 표시를 정리하고, 아레나 증강 선택 효과와 즐겨찾기 표시를 다듬었습니다.',
          '설정 화면의 항목을 정리했습니다.',
        ],
      },
    ],
  },
  {
    version: '0.1.4',
    headline: '홈 화면과 전적 검색이 찾아왔습니다',
    date: '2026-12-14',
    intro: '0.1.4 패치에 오신 것을 환영합니다! 이번 패치는 큽니다. 챔피언 선택 전후에 필요한 정보를 PoroL 한 곳에서 보실 수 있도록 새 화면을 여럿 준비했습니다.',
    sections: [
      {
        title: '새로운 홈 화면', go: 'homeArt', tag: 'new', preview: 'home',
        text: '이제 PoroL을 켜면 홈 화면이 여러분을 맞이합니다. 소환사 검색창과 게임 패치 노트를 바로 만나 보세요.',
        items: [
          '배경에 챔피언 일러스트가 표시되며, 설정에서 고를 수 있습니다.',
          '사이드바의 홈 버튼으로 언제든 돌아올 수 있습니다.',
        ],
      },
      {
        title: '전적 검색', go: 'search', tag: 'new', preview: 'matches',
        text: '소환사 이름만 입력하면 지난 경기를 살펴볼 수 있는 전적 검색이 도입됩니다!',
        items: [
          '솔로·자유 랭크를 나눠 보고, 티어 그래프와 지난 시즌 기록, LP 변동을 확인할 수 있습니다.',
          '경기를 펼치면 상세 기록이 나오며, 함께한 소환사도 모아 보여 드립니다.',
          '검색어 자동완성과 전적 갱신을 지원합니다.',
          '아레나 경기의 표시 방식을 새로 다듬었습니다.',
          '없는 소환사를 검색하면 안내 화면이 나타납니다.',
        ],
      },
      {
        title: '인게임 정보', go: 'ingame', tag: 'new', preview: 'ingame',
        text: '게임에 함께하는 참가자를 한눈에 살펴볼 수 있는 화면을 추가했습니다. 참가자 태그와 챔피언 파워 그래프를 확인해 보세요.',
        items: [
          '팀별 평균 티어와 예측 승률, 밴 챔피언, 피해 비율을 함께 보여 드립니다.',
          '선수별 티어와 룬·주문, 챔피언 게임 수, 최근 10판 승패를 확인할 수 있습니다.',
          '연승·연패, 라인꼬임 같은 태그로 선수의 최근 상태를 알려 드립니다.',
          '그래프에 마우스를 올리면 분 단위 승률이 나타납니다.',
          '닉네임을 누르면 그 소환사의 전적을 검색합니다.',
        ],
      },
      {
        title: '챔피언 패치 히스토리', go: 'rift', tag: 'new', preview: 'history',
        text: '내 챔피언이 언제 어떻게 바뀌었는지 따로 찾아보지 않으셔도 됩니다. 협곡 챔피언 화면에서 바로 확인하실 수 있습니다.',
      },
      {
        title: '칼바람 챔피언 선택', tag: 'changed', preview: 'aram',
        text: '칼바람에서도 빠르게 준비를 마칠 수 있도록 다음과 같이 변경했습니다.',
        items: ['룬이 자동으로 적용됩니다.', '대기석의 승률 표시가 삭제되었습니다.'],
      },
      {
        title: '오버레이 개선', tag: 'improved', preview: 'overlay',
        text: '게임 화면 위의 정보가 필요한 때에 알맞게 나타나도록 손봤습니다.',
        items: [
          '증강 티어 배지의 위치와 크기, 카드 인식을 다듬었습니다.',
          '스킬 순서는 게임이 시작된 뒤에만 표시됩니다.',
          '니달리, 엘리스, 제이스도 6레벨부터 스킬 순서가 표시됩니다.',
        ],
      },
      {
        title: '그 밖의 개선', tag: 'improved', preview: 'improvements',
        text: '자잘하지만 편리한 변화도 함께 담았습니다.',
        items: [
          '상단바에 새로고침 버튼이 추가되었습니다.',
          '티어표에 순위 변동이 표시됩니다.',
          '룬 적용이 가끔 무시되던 버그를 수정했습니다.',
        ],
      },
    ],
  },
  {
    version: '0.1.3',
    headline: '아수라장 증강, 이제 고민은 짧게',
    date: '2026-12-10',
    intro: '0.1.3 패치에 오신 것을 환영합니다! 이번 패치의 주인공은 아수라장 증강입니다.',
    sections: [
      {
        title: '아수라장 증강 티어', go: 'overlay', tag: 'new', preview: 'augments',
        text: '짧은 선택 시간에 표를 뒤지기는 어렵습니다. 증강을 고를 때 카드마다 내 챔피언 기준의 티어와 추천을 바로 보여 드립니다.',
        items: ['원하지 않으시면 설정에서 끌 수 있습니다.'],
      },
      {
        title: '다시 감지', tag: 'new', preview: 'redetect',
        text: '빌드가 열리지 않았나요? 챔피언 선택 중이나 게임 중에 "다시 감지"를 눌러 빌드를 열 수 있습니다.',
      },
      {
        title: '대기석', tag: 'improved', preview: 'bench',
        text: '칼바람과 아수라장의 대기석을 더 편하게 쓸 수 있도록 다듬었습니다.',
        items: [
          '교체를 기다리는 챔피언이 표시됩니다.',
          '대기석이 상단바 아래로 옮겨졌고, 챔피언 선택 중에는 모든 페이지에서 보입니다.',
        ],
      },
      {
        title: '버그 수정', tag: 'fixed', preview: 'fix',
        text: '협곡에서 챔피언을 골라도 가끔 반응이 없던 문제를 보완했습니다.',
      },
    ],
  },
  {
    version: '0.1.2',
    headline: '설치하자마자 바로 편하게',
    date: '2026-12-08',
    intro: '0.1.2 패치에 오신 것을 환영합니다! 설치하자마자 편하게 쓰실 수 있도록 기본 설정과 챔피언 선택 화면을 손봤습니다.',
    sections: [
      {
        title: '기본으로 켜지는 편의 기능', tag: 'changed', preview: 'settings',
        text: '이제 따로 설정을 찾지 않으셔도 됩니다.',
        items: [
          '자동 수락, 오버레이, 스킬 추천, 자동 스펠이 기본으로 켜집니다.',
          '점멸 D/F 위치는 첫 챔피언 선택에서 감지합니다.',
        ],
      },
      {
        title: '챔피언 선택 화면', tag: 'improved', preview: 'select',
        text: '챔피언을 고르기 전부터 도움이 되어 드리고자 합니다.',
        items: [
          '배정된 라인의 티어표가 먼저 열립니다.',
          '픽을 기다리는 화면과 화면 전환 효과가 추가되었습니다.',
        ],
      },
    ],
  },
  {
    version: '0.1.1',
    headline: '업데이트는 PoroL.exe 하나로',
    date: '2026-12-08',
    intro: '0.1.1은 업데이트 방식을 정리한 작은 패치입니다.',
    sections: [
      {
        title: '업데이터 통합', tag: 'changed', preview: 'updater',
        text: '업데이트 도구를 PoroL.exe 하나로 합쳤습니다. 0.1.0 사용자분은 ZIP을 한 번만 직접 다시 받아 주세요.',
      },
    ],
  },
  {
    version: '0.1.0',
    headline: 'PoroL의 첫 번째 패치',
    date: '2026-12-08',
    intro: 'PoroL에 오신 것을 환영합니다! 첫 버전에 담긴 기능을 소개합니다.',
    sections: [
      {
        title: '챔피언 티어표와 빌드', go: 'rift', tag: 'new', preview: 'tiers',
        text: '협곡, 칼바람, 아수라장, 아레나의 티어표와 빌드를 만나 보세요.',
        items: [
          '협곡은 라인·랭크·패치별 승률, 픽률, 밴률과 상대 챔피언, 듀오 시너지를 제공합니다.',
          '룬, 스펠, 아이템, 스킬 순서를 확인할 수 있으며 아수라장과 아레나는 증강 정보도 함께 제공합니다.',
        ],
      },
      {
        title: '챔피언 선택 연동', tag: 'new', preview: 'apply',
        text: '챔피언을 고르면 빌드가 자동으로 열리고, 룬과 스펠, 아이템이 게임 모드에 맞게 적용됩니다.',
      },
      {
        title: '게임을 돕는 도구', go: 'team', tag: 'new', preview: 'tools',
        text: '매칭 자동 수락(지연 0~8초), 칼바람 대기석, 스킬 순서 오버레이, 5:5 팀 나누기를 제공합니다.',
      },
      {
        title: '트레이와 업데이트', tag: 'new', preview: 'tray',
        text: '트레이에 상주하며 Windows 시작 시 함께 실행할 수 있고, 업데이트는 앱 안에서 받으실 수 있습니다.',
      },
    ],
  },
];

const previewLanes = [
  { icon: topIcon, label: '탑' },
  { icon: jungleIcon, label: '정글' },
  { icon: midIcon, label: '미드' },
  { icon: bottomIcon, label: '원딜' },
  { icon: supportIcon, label: '서폿' },
];
const previewTeams = [
  [86, 64, 103, 222, 412],
  [122, 234, 238, 51, 89],
];

function PreviewPortrait({ id }: { id: number }) {
  return <img src={`https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/champion-icons/${id}.png`} alt="" draggable={false} />;
}

function PreviewGlyph({ icon }: { icon: keyof typeof previewIcons }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
      <path d={previewIcons[icon]} />
    </svg>
  );
}

function PreviewTierRows() {
  return [86, 64, 103].map(id => (
    <div className="app-notes-preview-row app-notes-preview-tier" key={id}>
      <span className="app-notes-preview-dot" />
      <PreviewPortrait id={id} />
      <span className="app-notes-preview-field" />
    </div>
  ));
}

function PreviewToggle({ label }: { label: string }) {
  return <div className="app-notes-preview-row app-notes-preview-setting">{label}<span /></div>;
}

function NotesPreview({ preview }: { preview: Preview }) {
  let content;
  switch (preview) {
    case 'memory':
      content = (
        <div className="app-notes-memory">
          <PreviewGlyph icon="memory" />
          <span>v0.1.6</span><span className="memory-bar" /><span>135 MiB</span>
          <span>v0.1.7</span><span className="memory-bar" /><strong>2.34 MiB</strong>
        </div>
      );
      break;
    case 'win':
      content = <>
        {previewTeams.map(team => (
          <div className="app-notes-preview-team" key={team[0]}>
            {team.map(id => <PreviewPortrait key={id} id={id} />)}
          </div>
        ))}
        <span className="app-notes-preview-rate">46%</span>
        <span className="app-notes-preview-rate">54%</span>
        <div className="app-notes-preview-bar"><span /></div>
      </>;
      break;
    case 'build':
      content = <>
        <PreviewPortrait id={103} />
        <span className="app-notes-preview-arrow">›</span>
        <div className="app-notes-preview-build">
          아리 · 미드 빌드
          <div className="app-notes-preview-slots">
            {[0, 1, 2, 3, 4, 5].map(slot => <span key={slot} />)}
          </div>
        </div>
      </>;
      break;
    case 'matchup':
      content = (
        <div className="app-notes-preview-table">
          <div className="app-notes-preview-table-head"><span>챔피언</span><span>게임수</span><span>승률 ▾</span></div>
          {[[103, '56%', 'win'], [222, '53%', 'win'], [64, '47%', 'loss']].map(([id, rate, side]) => (
            <div className="app-notes-preview-table-row" key={id}>
              <PreviewPortrait id={id as number} /><span className="bar" /><span>{'12'.concat(String(id).slice(-1))}</span><strong className={String(side)}>{rate}</strong>
            </div>
          ))}
        </div>
      );
      break;
    case 'search':
      content = <>
        <div className="app-notes-preview-field">소환사 이름#태그</div>
        <div className="app-notes-preview-result"><PreviewPortrait id={103} />포롤#KR1<span>★</span></div>
        <div className="app-notes-preview-result"><PreviewPortrait id={222} />포로#KR2<span>최근</span></div>
      </>;
      break;
    case 'lanes':
      content = previewLanes.map(({ icon, label }) => (
        <div className="app-notes-preview-lane" key={label}>
          <span className="lane-icon" style={{ maskImage: `url("${icon}")` }} />
          {label}
        </div>
      ));
      break;
    case 'notification':
      content = <>
        <div className="app-notes-preview-bell">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round"><path d={previewIcons.bell} /></svg>
          <span>1</span>
        </div>
        <div className="app-notes-preview-notification"><PreviewPortrait id={78} />PoroL 패치노트 v{releases[0]!.version}</div>
      </>;
      break;
    case 'home':
      content = (
        <div className="app-notes-preview-window">
          <div className="app-notes-preview-sidebar">
            <span className="app-notes-preview-chip"><PreviewGlyph icon="home" /></span>
            <PreviewGlyph icon="search" />
            <PreviewGlyph icon="users" />
          </div>
          <div className="app-notes-preview-stack">
            <div className="app-notes-preview-field app-notes-preview-row"><PreviewGlyph icon="search" /></div>
            <div className="app-notes-preview-team">
              {previewTeams[0]!.map(id => <PreviewPortrait key={id} id={id} />)}
            </div>
          </div>
        </div>
      );
      break;
    case 'matches':
      content = (
        <div className="app-notes-preview-stack">
          {[{ id: 103, result: '승' }, { id: 222, result: '패' }, { id: 64, result: '승' }].map(({ id, result }) => (
            <div className="app-notes-preview-row app-notes-preview-match" data-loss={result === '패' || undefined} key={id}>
              <PreviewPortrait id={id} />{result}
            </div>
          ))}
        </div>
      );
      break;
    case 'ingame':
      content = (
        <div className="app-notes-preview-stack">
          <div className="app-notes-preview-row app-notes-preview-teams">
            {previewTeams.map(team => (
              <div className="app-notes-preview-team" key={team[0]}>
                {team.map(id => (
                  <div className="app-notes-preview-player" key={id}>
                    <PreviewPortrait id={id} />
                    <span className="app-notes-preview-field" />
                  </div>
                ))}
              </div>
            ))}
          </div>
          <svg className="app-notes-preview-graph" viewBox="0 0 200 32" preserveAspectRatio="none" fill="none">
            <path d="M0 16h200" stroke="var(--border)" />
            <path d="m0 26 29-5 28 3 28-12 29 5 29-9 28 2 29-7" stroke="var(--kda-3)" strokeWidth="2" strokeLinejoin="round" />
          </svg>
        </div>
      );
      break;
    case 'history':
      content = (
        <div className="app-notes-preview-row">
          <PreviewPortrait id={103} />
          <div className="app-notes-preview-timeline">
            <span><i className="app-notes-preview-dot" />버프</span>
            <span><i className="app-notes-preview-dot" />너프</span>
          </div>
        </div>
      );
      break;
    case 'aram':
    case 'bench':
      content = (
        <div className="app-notes-preview-stack">
          <div className="app-notes-preview-team">
            {previewTeams[1]!.map(id => <PreviewPortrait key={id} id={id} />)}
          </div>
          <span className="app-notes-preview-chip">
            {preview === 'aram' ? <><PreviewGlyph icon="check" />룬</> : <PreviewGlyph icon="swap" />}
          </span>
        </div>
      );
      break;
    case 'overlay':
      content = (
        <div className="app-notes-preview-screen">
          <svg viewBox="0 0 200 84" preserveAspectRatio="none" fill="none">
            <path d="M0 56 50 45l39-30L159 0h41v18l-42 7-46 27-43 12L0 76Z" fill="#385152" />
            <path d="M0 21 44 14l42 20 33 3 30 19 51-6" stroke="#666447" strokeWidth="5" />
            <path d="M26 21v-8m-4 4h8m118 22v-8m-4 4h8" stroke="var(--muted)" strokeWidth="2" />
          </svg>
          <div className="app-notes-preview-row">
            {['Q', 'W', 'E'].map(key => <span className="app-notes-preview-chip" key={key}>{key}</span>)}
          </div>
        </div>
      );
      break;
    case 'improvements':
      content = (
        <div className="app-notes-preview-row">
          <span className="app-notes-preview-chip"><PreviewGlyph icon="refresh" /></span>
          <span className="app-notes-preview-chip app-notes-preview-movement"><span>▲</span><span>▼</span></span>
          <span className="app-notes-preview-chip"><PreviewGlyph icon="rune" /><PreviewGlyph icon="check" /></span>
        </div>
      );
      break;
    case 'augments':
      content = (
        <div className="app-notes-preview-row">
          {['S', 'A', 'B'].map(tier => (
            <div className="app-notes-preview-augment" key={tier}>
              <PreviewGlyph icon="spark" />
              <span className="app-notes-preview-chip">{tier}</span>
            </div>
          ))}
        </div>
      );
      break;
    case 'redetect':
      content = <span className="app-notes-preview-chip"><PreviewGlyph icon="refresh" />다시 감지</span>;
      break;
    case 'fix':
      content = (
        <div className="app-notes-preview-row">
          <PreviewPortrait id={103} />
          <span className="app-notes-preview-chip"><PreviewGlyph icon="check" /></span>
        </div>
      );
      break;
    case 'settings':
      content = (
        <div className="app-notes-preview-stack">
          {['자동 수락', '오버레이', '스킬 추천', '자동 스펠'].map(label => <PreviewToggle key={label} label={label} />)}
        </div>
      );
      break;
    case 'select':
    case 'tiers':
      content = (
        <div className="app-notes-preview-row">
          {preview === 'select' && <span className="app-notes-preview-lane"><span className="lane-icon" style={{ maskImage: `url("${midIcon}")` }} /></span>}
          <div className="app-notes-preview-stack"><PreviewTierRows /></div>
        </div>
      );
      break;
    case 'updater':
      content = (
        <div className="app-notes-preview-row">
          <span className="app-notes-preview-file">ZIP</span>
          <PreviewGlyph icon="arrow" />
          <span className="app-notes-preview-file">PoroL.exe</span>
        </div>
      );
      break;
    case 'apply':
      content = (
        <div className="app-notes-preview-row">
          <PreviewPortrait id={103} />
          <PreviewGlyph icon="arrow" />
          {(['rune', 'spell', 'item'] as const).map(icon => (
            <div className="app-notes-preview-stack" key={icon}>
              <PreviewGlyph icon={icon} />
              <div className="app-notes-preview-slots"><span /></div>
            </div>
          ))}
        </div>
      );
      break;
    case 'tools':
      content = (
        <div className="app-notes-preview-stack">
          <PreviewToggle label="자동 수락" />
          {previewTeams.map(team => (
            <div className="app-notes-preview-team" key={team[0]}>
              {team.map(id => <PreviewPortrait key={id} id={id} />)}
            </div>
          ))}
        </div>
      );
      break;
    case 'tray':
      content = (
        <div className="app-notes-preview-row app-notes-preview-taskbar">
          <PreviewGlyph icon="windows" />
          <span className="app-notes-preview-field" />
          <span className="app-notes-preview-chip"><PreviewGlyph icon="download" /></span>
        </div>
      );
      break;
  }
  return <div className="app-notes-preview" aria-hidden="true">{content}</div>;
}

function showRelease(version: string) {
  const smooth = !window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  document.getElementById(`app-notes-${version}`)?.scrollIntoView({ behavior: smooth ? 'smooth' : 'auto', block: 'start' });
}

export function AppNotes({ onGo }: { onGo: (place: NotesPlace) => void }) {
  const latest = releases[0]!;
  const [active, setActive] = useState(latest.version);
  const page = useRef<HTMLElement>(null);
  // 목록에서 누른 버전은 직접 스크롤하기 전까지 유지한다. 맨 아래 버전들은 화면 위까지 올라오지 못한다.
  const picked = useRef(false);

  useEffect(() => {
    const scroller = page.current?.closest<HTMLElement>('.app');
    if (!scroller) return;
    const follow = () => {
      if (picked.current) return;
      const line = scroller.getBoundingClientRect().top + scroller.clientHeight * 0.35;
      const atEnd = scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2;
      const passed = releases.filter(({ version }, index) => index === 0 || atEnd
        || (document.getElementById(`app-notes-${version}`)?.getBoundingClientRect().top ?? Infinity) <= line);
      setActive(passed[passed.length - 1]!.version);
    };
    const release = () => { picked.current = false; };
    const inputs = ['wheel', 'pointerdown', 'keydown'] as const;
    scroller.addEventListener('scroll', follow, { passive: true });
    inputs.forEach(type => scroller.addEventListener(type, release, { passive: true }));
    return () => {
      scroller.removeEventListener('scroll', follow);
      inputs.forEach(type => scroller.removeEventListener(type, release));
    };
  }, []);

  return (
    <section className="app-notes-page" aria-label="PoroL 패치노트" ref={page}>
      <header className="app-notes-hero">
        <div className="app-notes-art" style={{ backgroundImage: `url(${poroSplash})` }} aria-hidden="true" />
        <h1>PoroL 패치노트 <span>v{latest.version}</span></h1>
        <p className="app-notes-headline">{latest.headline}</p>
        <p>{latest.intro}</p>
        <ul className="app-notes-summary">
          {(Object.keys(tags) as (keyof typeof tags)[]).map(tag => {
            const count = latest.sections.filter(section => section.tag === tag).length;
            return count > 0 && <li key={tag} data-tag={tag}>{tags[tag]} {count}</li>;
          })}
        </ul>
      </header>
      <nav className="app-notes-nav" aria-label="버전 바로가기">
        {releases.map(({ version, date }) => (
          <button type="button" key={version} aria-current={active === version ? 'true' : undefined}
            onClick={() => { picked.current = true; setActive(version); showRelease(version); }}>
            v{version}{date && <time dateTime={date}>{date.slice(5).replace('-', '.')}</time>}
          </button>
        ))}
      </nav>
      <div className="app-notes-list">
      {releases.map(({ version, headline, date, intro, sections }, index) => (
        <article key={version} id={`app-notes-${version}`}>
          <header>
            <h2>v{version}{date && <time dateTime={date}>{date}</time>}</h2>
            {index > 0 && <><p className="app-notes-headline">{headline}</p><p className="app-notes-intro">{intro}</p></>}
          </header>
          {sections.map(({ title, tag, text, items, go, preview }) => (
            <section key={title} data-preview={preview}>
              <NotesPreview preview={preview} />
              <div className="app-notes-card-body">
                <h3>{title}<span data-tag={tag}>{tags[tag]}</span></h3>
                <p>{text}</p>
                {items && <ul>{items.map(item => <li key={item}>{item}</li>)}</ul>}
                {go && <button type="button" className="app-notes-go" onClick={() => onGo(go)}>{places[go]}<span aria-hidden="true">›</span></button>}
              </div>
            </section>
          ))}
        </article>
      ))}
      </div>
    </section>
  );
}
