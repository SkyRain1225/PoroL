import type { Skill } from './api/tierApi';

const skills: Skill[] = ['Q', 'W', 'E', 'R'];

export function SkillOrderGrid({ order }: { order: Skill[] }) {
  return (
    <table className="build-skill-grid" aria-label="레벨별 스킬 순서">
      <tbody>
        {skills.map((skill) => (
          <tr key={skill}>
            <th scope="row">{skill}</th>
            {order.map((chosen, index) => (
              <td key={index} data-selected={chosen === skill}>{chosen === skill ? index + 1 : ''}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

// 레벨별 스킬 순서를 한 줄 배지로 보여 준다(표 대신).
export function SkillOrderLine({ order }: { order: Skill[] }) {
  return (
    <ol className="build-skill-order" aria-label="레벨별 스킬 순서">
      {order.map((skill, index) => (
        <li key={index} data-skill={skill} aria-label={`${index + 1}레벨 ${skill}`}>{skill}</li>
      ))}
    </ol>
  );
}
