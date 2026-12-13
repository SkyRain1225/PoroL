// 팀 키 → [한글 이름, CommunityDragon 팀 아이콘 파일]
export const arenaTeams = new Map<string, readonly [name: string, icon: string]>([
  ['PORO', ['포로', 'teamporos']], ['MINION', ['미니언', 'teamminions']], ['SCUTTLE', ['집게발', 'teamscuttles']],
  ['KRUG', ['돌거북', 'teamkrugs']], ['RAPTOR', ['칼날부리', 'teamraptors']], ['WOLF', ['늑대', 'teamwolves']],
  ['GROMP', ['두꺼비', 'teamgromp']], ['SENTINEL', ['파수꾼', 'teamsentinel']],
]);
export const arenaTeamIcon = (file: string) => `https://raw.communitydragon.org/latest/game/assets/ux/cherry/teamicons/${file}.png`;
