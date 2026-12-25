<script lang="ts">
// UI3l T7 命令页主从共享类型（右列 CommandDetail 用；权威定义在 CommandList.vue，此处再导出便于引用）
export type { BushRule } from '../../api'
export type { DetailSel, ComboItem, Checks } from './CommandList.vue'
</script>

<script setup lang="ts">
// UI3l T7 右列：头（图标 + 母命令 + 说明 + 徽标）+「规则」区（参数胶囊/无参数 + 最近调用 + 移除）
// +「添加参数组合」行（母命令固定，只输参数；三行实时校验 + 解析行）+「推荐组合」区（仅内置库命令）。
// 移除可执行条目走父级 removeRule（内含 ConfirmDialog）；「不会执行」条目行显原因且不可重新添加。
// 推荐 chip 点击 = 放行/移除（即时生效，存储 +1/−1）。hover 零位移。
import { computed, ref } from 'vue'
import type { BushRule } from '../../api'
import type { Checks, DetailSel } from './CommandList.vue'

interface Props {
  sel: DetailSel | null
  argsOf: (cmd: string) => string[]
  precheck: (cmd: string) => string | null
  isReleased: (cmd: string) => boolean
  lastCallOf: (cmd: string) => string
  checks: (cmd: string) => Checks
  release: (cmd: string) => Promise<void>
  removeRule: (rule: BushRule) => Promise<void>
  iconFor: (cat: string) => string
  colorFor: (cat: string) => string
}
const props = defineProps<Props>()

// 组尾「+ 添加参数组合」：母命令固定、只输参数；解析行 = 命令/参数（无参数显示「无参数」）
const argInput = ref('')
function fullOf(): string {
  if (!props.sel) return ''
  const extra = argInput.value.trim()
  return extra ? `${props.sel.key} ${extra}` : props.sel.key
}
const ck = computed<Checks>(() => props.checks(fullOf()))
const canAdd = computed(() => {
  if (!props.sel) return false
  const f = fullOf()
  return f.trim() !== '' && ck.value.tok.ok && ck.value.meta.ok && ck.value.priv.ok && !props.precheck(f)
})
async function onAdd() {
  if (!props.sel || !canAdd.value) return
  await props.release(fullOf())
  argInput.value = ''
}
// 推荐 chip 移除：找该组合对应的可执行规则（非「不会执行」条目）再走 removeRule（含确认）
function comboRule(cmd: string): BushRule | undefined {
  if (!props.sel) return undefined
  return props.sel.rules.find((r) => r.tokens.trim() === cmd.trim() && !props.precheck(r.tokens))
}
</script>

<template>
  <div v-if="sel" class="cmddetail">
    <div class="cd-head">
      <span class="head-ico" :style="{ color: colorFor(sel.cat) }" v-html="iconFor(sel.cat)"></span>
      <div class="head-main">
        <div class="head-title">
          <span class="head-key mono">{{ sel.key }}</span>
          <span class="head-desc">{{ sel.desc || '自定义命令' }}</span>
        </div>
        <div class="head-badges">
          <span v-if="sel.rules.length" class="hd-badge b-exec">{{ sel.rules.length }} 条规则</span>
          <span v-if="sel.combos.length" class="hd-badge b-rec">推荐 {{ sel.combos.length }} 项</span>
          <span v-if="sel.hasBad" class="hd-badge b-bad" :title="sel.badReasons.join('；')">
            不会执行 · {{ sel.badReasons.join('；') }}
          </span>
        </div>
      </div>
    </div>

    <div class="cd-sec">
      <div class="sec-title">规则</div>
      <div v-if="sel.rules.length" class="sec-rows">
        <div v-for="r in sel.rules" :key="r.id" class="rule-row">
          <span class="cmd-args">
            <template v-if="argsOf(r.tokens).length">
              <span v-for="(a, i) in argsOf(r.tokens)" :key="i" class="cmd-arg">{{ a }}</span>
            </template>
            <span v-else class="cmd-arg none">无参数</span>
          </span>
          <span v-if="precheck(r.tokens)" class="norun" :title="precheck(r.tokens) || ''">
            不会执行 · {{ precheck(r.tokens) }}
          </span>
          <template v-else>
            <span v-if="lastCallOf(r.tokens)" class="lastcall" :title="`最近调用 ${lastCallOf(r.tokens)}`">最近 {{ lastCallOf(r.tokens) }}</span>
            <button class="rule-x" title="移除" @click="() => removeRule(r)">
              <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
            </button>
          </template>
        </div>
      </div>
      <div v-else class="sec-empty">暂无规则</div>

      <!-- 添加参数组合：母命令固定 + 参数输入 + 实时三行校验 + 解析行（「不会执行」条目不可重新添加） -->
      <div v-if="!sel.hasBad" class="cd-add">
        <div class="add-input-row">
          <span class="add-key mono">{{ sel.key }}</span>
          <input
            v-model="argInput"
            class="add-input mono"
            :placeholder="sel.combos.length ? '添加参数组合（只输入参数部分）' : '参数（留空 = 无参数命令）'"
            spellcheck="false"
          />
        </div>
        <div v-if="argInput.trim()" class="add-parse">
          <span class="parse-label">命令</span>
          <span class="parse-cmd mono">{{ sel.key }}</span>
          <span class="parse-label">参数</span>
          <span v-if="argsOf(fullOf()).length" class="cmd-args">
            <span v-for="(a, i) in argsOf(fullOf())" :key="i" class="cmd-arg">{{ a }}</span>
          </span>
          <span v-else class="cmd-args-none">无参数</span>
        </div>
        <div v-if="argInput.trim()" class="add-ck">
          <span :class="ck.tok.ok ? 'ok' : 'bad'">{{ ck.tok.detail }}</span>
          <span :class="ck.meta.ok ? 'ok' : 'bad'">{{ ck.meta.ok ? '无特殊字符' : ck.meta.detail }}</span>
          <span :class="ck.priv.ok ? 'ok' : 'bad'">{{ ck.priv.ok ? '非特权' : ck.priv.detail }}</span>
        </div>
        <button
          class="btn btn-secondary small add-btn"
          :disabled="!canAdd || isReleased(fullOf())"
          @click="onAdd"
        >{{ isReleased(fullOf()) ? '已放行' : '+ 添加参数组合' }}</button>
      </div>
      <div v-else class="cd-badnote">该命令被安全规则拦截，无法添加或执行（原因见上方徽标）</div>
    </div>

    <!-- 推荐组合（仅内置库命令）：chips 逐个放行/移除（即时生效，存储 +1/−1） -->
    <div v-if="sel.isBuiltin && sel.combos.length" class="cd-sec">
      <div class="sec-title">推荐组合</div>
      <div class="rec-chips">
        <button
          v-for="c in sel.combos"
          :key="c.cmd"
          class="combo-chip"
          :class="{ on: isReleased(c.cmd) }"
          :title="isReleased(c.cmd) ? `移除 ${c.cmd}` : `放行 ${c.cmd}`"
          @click="isReleased(c.cmd)
            ? removeRule(comboRule(c.cmd)!)
            : release(c.cmd)"
        >
          <span class="cmd-args">
            <template v-if="argsOf(c.cmd).length"><span v-for="(a, i) in argsOf(c.cmd)" :key="i" class="cmd-arg">{{ a }}</span></template>
            <span v-else class="cmd-arg none">无参数</span>
          </span>
          <span class="combo-state">{{ isReleased(c.cmd) ? '已放行' : '放行' }}</span>
        </button>
      </div>
    </div>
  </div>
  <div v-else class="cd-empty">从左侧选择一个命令</div>
</template>

<style scoped>
.mono { font-family: var(--font-mono, monospace); }
.cmddetail { display: flex; flex-direction: column; gap: 14px; min-width: 0; }
.cd-empty { font-size: var(--font-13); color: var(--text-3); text-align: center; padding: 40px 0; }
.cd-head { display: flex; align-items: flex-start; gap: 10px; }
.head-ico { display: inline-flex; flex: none; margin-top: 2px; }
.head-main { flex: 1; min-width: 0; }
.head-title { display: flex; align-items: baseline; gap: 8px; flex-wrap: wrap; }
.head-key { font-size: 16px; font-weight: 600; color: var(--text-1); font-family: var(--font-mono, monospace); }
.head-desc { font-size: var(--font-12); color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.head-badges { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 6px; }
.hd-badge {
  font-size: 11px; padding: 1px 8px; border-radius: var(--r-pill);
  border: 1px solid var(--line2); color: var(--text-2);
}
.hd-badge.b-exec { color: var(--ok); border-color: color-mix(in srgb, var(--ok) 40%, transparent); }
.hd-badge.b-rec { color: var(--acc); border-color: color-mix(in srgb, var(--acc) 40%, transparent); }
.hd-badge.b-bad { color: var(--warn); border-color: color-mix(in srgb, var(--warn) 40%, transparent); }
.cd-sec {
  border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass); padding: 10px 12px;
}
.sec-title { font-size: var(--font-13); font-weight: 600; color: var(--text-2); margin-bottom: 8px; }
.sec-rows { display: flex; flex-direction: column; }
.sec-empty { font-size: var(--font-12); color: var(--text-3); }
.rule-row {
  display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
  padding: 6px 0; border-bottom: 1px solid var(--border);
}
.rule-row:last-child { border-bottom: none; }
.cmd-args { display: inline-flex; gap: 4px; flex-wrap: wrap; }
.cmd-arg {
  font-size: 12.5px; color: var(--text-2);
  background: rgba(255, 255, 255, 0.06);
  border-radius: 4px; padding: 1px 6px; white-space: nowrap;
}
.cmd-arg.none { background: none; padding: 0; color: var(--text-3); font-size: var(--font-12); }
.norun {
  font-size: 11px; padding: 1px 7px; border-radius: var(--r-pill);
  color: var(--warn); border: 1px solid color-mix(in srgb, var(--warn) 50%, transparent);
  margin-left: auto;
}
.lastcall { font-size: var(--font-11); color: var(--text-3); margin-left: auto; }
.rule-x {
  display: inline-flex; align-items: center; justify-content: center;
  width: 26px; height: 26px; border-radius: var(--r-sm);
  border: 1px solid transparent; background: transparent; color: var(--text-3); cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
}
.rule-x:hover { border-color: var(--line2); color: var(--danger); }
.cd-add { margin-top: 10px; padding-top: 10px; border-top: 1px dashed var(--line); display: flex; flex-direction: column; gap: 8px; }
.add-input-row { display: flex; align-items: center; gap: 8px; }
.add-key { font-size: var(--font-13); font-weight: 600; color: var(--text-1); font-family: var(--font-mono, monospace); min-width: 72px; }
.add-input {
  flex: 1; min-width: 120px; height: 30px; padding: 0 10px;
  font-size: var(--font-13); border: 1px solid var(--line2); border-radius: var(--r-sm);
  background: var(--bg-glass); color: var(--text-1); font-family: var(--font-mono, monospace);
}
.add-parse {
  display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
  padding: 6px 10px; border: 1px dashed var(--line); border-radius: var(--r-sm); background: var(--bg-glass);
}
.parse-label { font-size: 11px; color: var(--text-3); }
.parse-cmd { font-size: 15px; font-weight: 600; color: var(--text-1); font-family: var(--font-mono, monospace); }
.cmd-args-none { font-size: 11px; color: var(--text-3); }
.add-ck { display: flex; flex-wrap: wrap; gap: 8px; font-size: 11px; }
.add-ck .ok { color: var(--ok); }
.add-ck .bad { color: var(--danger); }
.add-btn { height: 30px; align-self: flex-start; }
.cd-badnote {
  margin-top: 10px; padding: 8px 10px; font-size: var(--font-12); color: var(--warn);
  background: rgba(251, 191, 36, 0.08); border: 1px solid rgba(251, 191, 36, 0.3); border-radius: var(--r-sm);
}
.rec-chips { display: flex; flex-wrap: wrap; gap: 6px; }
.combo-chip {
  display: inline-flex; align-items: center; gap: 6px;
  height: 26px; padding: 0 8px; font-size: var(--font-12);
  border: 1px solid var(--line2); border-radius: var(--r-pill);
  background: var(--bg-glass); color: var(--text-1); cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
}
.combo-chip:hover { border-color: var(--acc); color: var(--acc); }
.combo-chip.on { border-color: var(--ok); color: var(--ok); }
.combo-state { font-size: 11px; color: var(--text-3); }
.combo-chip.on .combo-state { color: var(--ok); }
</style>
