// What a hunk is inside of, for highlighting it without the rest of its file.
//
// The highlighter reads each hunk as if a file started there, so a hunk that opens inside a class has its
// methods read as calls and everything after them coloured wrongly. The line git puts in the hunk's header and
// the brackets the hunk closes but never opened say enough about what's above it to set that right.

import { getSingularPatch, type FileDiffMetadata } from "@pierre/diffs"

const SCRIPT_FILE = /\.[cm]?[jt]sx?$/
const CLASS = /^\s*(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?class\b/
const OPENERS: Record<string, string> = { "}": "{", ")": "(", "]": "[" }

const indentOf = (line: string) => line.length - line.trimStart().length
const isComment = (line: string) => /^\s*(?:\*|\/[/*])/.test(line)

/** How far the code is indented per level: the commonest step between lines, or null if there's none to go by. */
export function indentUnit(lines: string[]): number | null {
  const steps = new Map<number, number>()
  let previous: number | null = null
  for (const line of lines) {
    if (line.trim() === "" || isComment(line)) continue
    const indent = indentOf(line)
    const step = previous == null ? 0 : Math.abs(indent - previous)
    if (step > 0) steps.set(step, (steps.get(step) ?? 0) + 1)
    previous = indent
  }
  let best: number | null = null
  for (const [step, count] of steps) {
    const most = best == null ? 0 : (steps.get(best) ?? 0)
    if (count > most || (count === most && best != null && step < best)) best = step
  }
  return best
}

/** The brackets that open above the hunk and close in it, by the indentation they close at, outermost first. */
function enclosing(lines: string[]): { indent: number; openers: string }[] {
  const found: { indent: number; openers: string }[] = []
  let least = Infinity
  for (const line of lines) {
    if (line.trim() === "" || isComment(line)) continue
    const indent = indentOf(line)
    if (indent >= least) continue
    least = indent
    const closers = /^[\])}]+/.exec(line.trimStart())?.[0] ?? ""
    if (closers) found.unshift({ indent, openers: [...closers].reverse().map((c) => OPENERS[c]).join("") })
  }
  return found
}

/**
 * Code to read before one side of a hunk so it's highlighted as it would be in its file, or undefined to read it
 * as it is. `heading` is the line in the hunk's header and `unit` the file's indentation.
 */
export function grammarContext(
  filename: string,
  heading: string | undefined,
  lines: string[],
  unit: number | null,
): string | undefined {
  if (!SCRIPT_FILE.test(filename)) return undefined
  const context: string[] = []
  const first = lines.find((l) => l.trim() !== "" && !isComment(l))
  if (heading != null && first != null && CLASS.test(heading)) {
    const member = indentOf(heading) + (unit ?? 2)
    const around = enclosing(lines)
    const atMember = around.find((e) => e.indent === member)
    if (indentOf(first) === member && !atMember) {
      context.push("class _ {")
    } else if (atMember) {
      context.push("class _ {", memberOpening(atMember.openers))
      // Inside a member, `})` usually ends a callback.
      context.push(...around.filter((e) => e.indent > member).map((e) => (e.openers === "({" ? "(() => {" : e.openers)))
    }
  }
  // A hunk that starts partway through a block comment.
  const top = lines.find((l) => l.trim() !== "")
  if (top != null && /^\s*\*(?:\s|\/|$)/.test(top)) context.push("/**")
  return context.length > 0 ? context.join("\n") : undefined
}

/** The start of a class member that leaves `openers` open. */
function memberOpening(openers: string): string {
  if (openers === "{") return "_() {"
  if (openers.startsWith("(")) return openers === "({" ? "_(_: {" : `_${openers}`
  return `_ = ${openers}`
}

/** Parses one file's patch for the diff view, noting what each hunk is inside of so it's highlighted right. */
export function parseDiff(patch: string): FileDiffMetadata {
  const diff = getSingularPatch(patch)
  const unit = indentUnit(diff.additionLines) ?? indentUnit(diff.deletionLines)
  const context = (file: string, heading: string | undefined, lines: string[], start: number, count: number) =>
    grammarContext(file, heading, lines.slice(start, start + count), unit)
  return {
    ...diff,
    hunks: diff.hunks.map((h) => ({
      ...h,
      grammarContext: {
        additions: context(diff.name, h.hunkContext, diff.additionLines, h.additionLineIndex, h.additionCount),
        deletions: context(diff.prevName ?? diff.name, h.hunkContext, diff.deletionLines, h.deletionLineIndex, h.deletionCount),
      },
    })),
  }
}
