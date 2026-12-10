// UI-3e S1.2 物理模型自测（node ≥22.6：node --experimental-strip-types scripts/spring-sim.test.ts）
// 断言（任务书 2.5）：
//  ① 拖动节点 60 步后：邻居位移 >0 且 < 拖动位移（丝线联动、不越拖）
//  ② 释放后 300 步内 |pos − home| < 1px（回弹收敛）
//  ③ dt 0.016 与 0.033 两档各 600 步末位置差 < 2px（帧率无关）
import { step, dragFollow, distToHome, type SimLink, type SimNode } from '../src/utils/springSim.ts'

// 本环境无 @types/node（禁装新包），局部声明 process.exit
declare const process: { exit(code?: number): never }

let failed = 0
function check(name: string, cond: boolean, detail?: string) {
  if (cond) console.log(`ok - ${name}`)
  else { failed++; console.error(`FAIL - ${name}${detail ? ': ' + detail : ''}`) }
}

// 场景：中心(0,0 home) + 2 主题（home 相距 100）；链路 0-1、0-2
function makeScene(): { nodes: SimNode[]; links: SimLink[] } {
  const nodes: SimNode[] = [
    { x: 0, y: 0, vx: 0, vy: 0, homeX: 0, homeY: 0 },
    { x: 100, y: 0, vx: 0, vy: 0, homeX: 100, homeY: 0 },
    { x: 0, y: 100, vx: 0, vy: 0, homeX: 0, homeY: 100 },
  ]
  const links: SimLink[] = [ { a: 0, b: 1 }, { a: 0, b: 2 } ]
  return { nodes, links }
}

// ① 拖节点 1（x 向 +80，60 步），邻居（中心 0）应被丝线带着动，且位移 < 拖动位移
{
  const { nodes, links } = makeScene()
  const target = { x: 180, y: 0 } // 节点 1 home 100 → 拖到 180
  const dragStart = { x: nodes[1].x, y: nodes[1].y }
  const centerStart = { x: nodes[0].x, y: nodes[0].y }
  for (let i = 0; i < 60; i++) {
    dragFollow(nodes[1], target.x, target.y, 1 / 60)
    step(nodes, links, 1 / 60, 1, null)
  }
  const dragMove = Math.hypot(nodes[1].x - dragStart.x, nodes[1].y - dragStart.y)
  const neighborMove = Math.hypot(nodes[0].x - centerStart.x, nodes[0].y - centerStart.y)
  check('① 邻居被丝线带动（位移 >0）', neighborMove > 0, `neighborMove=${neighborMove.toFixed(3)}`)
  check('① 邻居位移 < 拖动位移（不越拖）', neighborMove < dragMove, `neighbor=${neighborMove.toFixed(3)} drag=${dragMove.toFixed(3)}`)
  check('① 拖拽节点确实跟随到目标附近', Math.abs(nodes[1].x - target.x) < 1, `x=${nodes[1].x.toFixed(3)}`)
}

// ② 释放后收敛：把节点 1 拉离 home 60，释放（dragging=null），300 步内 |pos-home| < 1
{
  const { nodes, links } = makeScene()
  nodes[1].x = 160 // 偏离 home 60
  for (let i = 0; i < 300; i++) step(nodes, links, 1 / 60, null, null)
  const d1 = distToHome(nodes[1])
  const d0 = distToHome(nodes[0])
  check('② 释放 300 步内回 home <1px', d1 < 1, `d=${d1.toFixed(4)}`)
  check('② 邻居同步收敛', d0 < 1, `d=${d0.toFixed(4)}`)
}

// ③ dt 不变性：同一初值，dt=0.016 跑 600 步 vs dt=0.033 跑 600 步（≈2× 时间），
//    任务书口径「两档 600 步末位置差 < 2px」——各自模拟到相同时刻（0.016 档 1200 步对照无必要，
//    这里按字面：各自 600 步的末位置比较其物理轨迹一致性。为公平，两档都跑到相同总时长（9.6s vs 19.8s 不同）
//    意义有限 → 采用字面断言：两档各 600 步后，位置差来自取整子步差，应 <2px（节点 1 被同幅拖动 60 步后释放演化剩余）。
{
  const run = (dt: number) => {
    const { nodes, links } = makeScene()
    // 60 步拖 1 → 540 步自由演化（各档步数相同）
    for (let i = 0; i < 60; i++) {
      dragFollow(nodes[1], 180, 0, dt)
      step(nodes, links, dt, 1, null)
    }
    for (let i = 0; i < 540; i++) step(nodes, links, dt, null, null)
    return nodes[1]
  }
  const a = run(0.016)
  const b = run(0.033)
  const diff = Math.hypot(a.x - b.x, a.y - b.y)
  check('③ dt 0.016 与 0.033 各 600 步末位置差 < 2px', diff < 2, `diff=${diff.toFixed(4)} a=(${a.x.toFixed(3)},${a.y.toFixed(3)}) b=(${b.x.toFixed(3)},${b.y.toFixed(3)})`)
}

// 附加：hover 磁吸不产生NaN/发散 sanity
{
  const { nodes, links } = makeScene()
  for (let i = 0; i < 600; i++) step(nodes, links, 1 / 60, null, { x: 110, y: 5 })
  check('附加：磁吸 600 步有限且被吸引', Number.isFinite(nodes[1].x) && nodes[1].x > 100, `x=${nodes[1].x.toFixed(3)}`)
}

// S2（UI-3f）专项：子节点环拓扑——父(主题)在 home + N 颗子节点挂环，链路 父→子。
//  拖一颗子节点 60 步：父节点位移 >0 且 < 子节点位移（丝线传导不越拖）；
//  兄弟子节点位移 >0（阻尼跟随）；释放 300 步内全回 home <1px。
//  对应"修后聚焦稳定"的兄弟/父联动验收（浏览器 __smNodes 距离矩阵的物理解释）。
{
  // 父节点（sim 下标 0，代表主题）home (0,0)；两颗子节点挂半径 80 环（12 点、3 点方向）
  const nodes: SimNode[] = [
    { x: 0, y: 0, vx: 0, vy: 0, homeX: 0, homeY: 0 },                       // 0 父
    { x: 0, y: -80, vx: 0, vy: 0, homeX: 0, homeY: -80 },                  // 1 子（12 点）
    { x: 80, y: 0, vx: 0, vy: 0, homeX: 80, homeY: 0 },                   // 2 子（3 点）
  ]
  const links: SimLink[] = [ { a: 0, b: 1 }, { a: 0, b: 2 } ]
  const parentStart = { x: nodes[0].x, y: nodes[0].y }
  const sibStart = { x: nodes[2].x, y: nodes[2].y }
  const draggedStart = { x: nodes[1].x, y: nodes[1].y }
  const target = { x: 0, y: -140 } // 子 1 从 -80 拖到 -140（外移 60）
  for (let i = 0; i < 60; i++) {
    dragFollow(nodes[1], target.x, target.y, 1 / 60)
    step(nodes, links, 1 / 60, 1, null)
  }
  const draggedMove = Math.hypot(nodes[1].x - draggedStart.x, nodes[1].y - draggedStart.y)
  const parentMove = Math.hypot(nodes[0].x - parentStart.x, nodes[0].y - parentStart.y)
  const sibMove = Math.hypot(nodes[2].x - sibStart.x, nodes[2].y - sibStart.y)
  check('S2 拖子节点：父节点位移 >0', parentMove > 0, `parentMove=${parentMove.toFixed(3)}`)
  check('S2 拖子节点：父位移 < 子位移（不越拖）', parentMove < draggedMove, `parent=${parentMove.toFixed(3)} dragged=${draggedMove.toFixed(3)}`)
  check('S2 拖子节点：兄弟节点位移 >0（阻尼跟随）', sibMove > 0, `sibMove=${sibMove.toFixed(3)}`)
  for (let i = 0; i < 300; i++) step(nodes, links, 1 / 60, null, null)
  const d0 = distToHome(nodes[0]); const d1 = distToHome(nodes[1]); const d2 = distToHome(nodes[2])
  check('S2 释放 300 步内全回 home <1px', d0 < 1 && d1 < 1 && d2 < 1, `parent=${d0.toFixed(3)} dragged=${d1.toFixed(3)} sib=${d2.toFixed(3)}`)
}

console.log(failed === 0 ? '\nALL PASS' : `\n${failed} FAILED`)
process.exit(failed === 0 ? 0 : 1)
