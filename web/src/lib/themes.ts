// Syntax themes of our own, registered with @pierre/diffs alongside the bundled ones.

import { registerCustomTheme } from "@pierre/diffs"

type Theme = (typeof import("@shikijs/themes/catppuccin-mocha"))["default"]

/**
 * Catppuccin Mocha on a darker, warmer background (the surfaces of the original Catppuccin), with the
 * accents untouched and quieter comments.
 */
export const MOCHA_DARKER = "catppuccin-mocha-darker"

const MOCHA_DARKER_COLORS: Record<string, string> = {
  "#11111b": "#161320", // crust
  "#181825": "#1f1d2e", // mantle
  "#1e1e2e": "#191724", // base
  "#313244": "#302d41", // surface0
  "#45475a": "#575268", // surface1
  "#585b70": "#6e6c7e", // surface2
  "#6c7086": "#6e6c7e", // overlay0
  "#9399b2": "#c3bac6", // overlay2
  "#cdd6f4": "#d9e0ee", // text
}
const MOCHA_DARKER_COMMENT = "#6e6c7e"

/** Swaps the palette in a color, keeping any alpha suffix (`#cba6f733`). */
function recolor(value: string, palette: Record<string, string>): string {
  const swapped = palette[value.slice(0, 7).toLowerCase()]
  return swapped ? swapped + value.slice(7) : value
}

const isComment = (scope: string | string[] | undefined) => (Array.isArray(scope) ? scope : [scope]).includes("comment")

async function loadMochaDarker(): Promise<Theme> {
  const { default: mocha } = await import("@shikijs/themes/catppuccin-mocha")
  const colors = Object.fromEntries(
    Object.entries(mocha.colors ?? {}).map(([key, value]) => [key, recolor(value, MOCHA_DARKER_COLORS)]),
  )
  const tokenColors = (mocha.tokenColors ?? []).map((rule) => {
    const { foreground, background } = rule.settings
    return {
      ...rule,
      settings: {
        ...rule.settings,
        foreground: isComment(rule.scope)
          ? MOCHA_DARKER_COMMENT
          : foreground && recolor(foreground, MOCHA_DARKER_COLORS),
        background: background && recolor(background, MOCHA_DARKER_COLORS),
      },
    }
  })
  return { ...mocha, name: MOCHA_DARKER, displayName: "Catppuccin Mocha Darker", colors, tokenColors }
}

registerCustomTheme(MOCHA_DARKER, loadMochaDarker)
