import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react"
import { SidebarNavigateContext } from "@/lib/sidebar"
import { cn } from "@/lib/utils"

/** Below this the sidebar starts collapsed and opens over the diff instead of beside it. */
const WIDE_QUERY = "(min-width: 1024px)"

function subscribeWide(onChange: () => void) {
  const query = window.matchMedia(WIDE_QUERY)
  query.addEventListener("change", onChange)
  return () => query.removeEventListener("change", onChange)
}

const isWide = () => window.matchMedia(WIDE_QUERY).matches

/** Your choice on a wide screen, kept while you switch tabs. */
let wideOpen = true

/** The pull page body: a collapsible sticky sidebar and the diff column. */
export function ReviewColumns({ aside, children }: { aside: ReactNode; children: ReactNode }) {
  const wide = useSyncExternalStore(subscribeWide, isWide)
  const [narrowOpen, setNarrowOpen] = useState(false)
  const [wasWide, setWasWide] = useState(wide)
  const [openWide, setOpenWide] = useState(wideOpen)
  const open = wide ? openWide : narrowOpen
  const overlay = !wide && open
  const ref = useRef<HTMLElement>(null)
  const columns = useRef<HTMLDivElement>(null)
  // The floating toggle shows only once the review is on screen, so it doesn't sit over the page header.
  const [inView, setInView] = useState(false)

  function setOpen(next: boolean) {
    if (wide) {
      wideOpen = next
      setOpenWide(next)
    } else setNarrowOpen(next)
  }

  // Collapsed again whenever the screen gets narrow.
  if (wide !== wasWide) {
    setWasWide(wide)
    setNarrowOpen(false)
  }

  // Over the diff, close on a click outside or Escape, and keep the page still so a swipe scrolls only the sidebar.
  useEffect(() => {
    if (!overlay) return
    const root = document.documentElement
    const previousOverflow = root.style.overflow
    root.style.overflow = "hidden"
    const onPointerDown = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) setNarrowOpen(false)
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setNarrowOpen(false)
    }
    document.addEventListener("pointerdown", onPointerDown)
    document.addEventListener("keydown", onKeyDown)
    return () => {
      root.style.overflow = previousOverflow
      document.removeEventListener("pointerdown", onPointerDown)
      document.removeEventListener("keydown", onKeyDown)
    }
  }, [overlay])

  useEffect(() => {
    const el = columns.current
    if (wide || !el) return
    const observer = new IntersectionObserver(([entry]) => setInView(entry.isIntersecting))
    observer.observe(el)
    return () => observer.disconnect()
  }, [wide])

  const toggle = (className: string) => (
    <button
      type="button"
      onClick={() => setOpen(!open)}
      aria-expanded={open}
      aria-label={open ? "Collapse sidebar" : "Expand sidebar"}
      title={open ? "Collapse sidebar" : "Expand sidebar"}
      className={cn(
        "flex shrink-0 items-center justify-center border text-neutral-500 hover:text-neutral-900 dark:hover:text-neutral-100",
        className,
      )}
    >
      <svg viewBox="0 0 16 16" className="size-4" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden>
        <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5" />
        <path d="M6 2.75v10.5" />
        <path d={open ? "M10.5 6.5 9 8l1.5 1.5" : "M9 6.5 10.5 8 9 9.5"} strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </button>
  )

  const inlineToggle = toggle(
    "size-7 rounded-md border-neutral-300 hover:bg-neutral-100 dark:border-neutral-700 dark:hover:bg-neutral-900",
  )

  const content = (
    <SidebarNavigateContext.Provider value={() => overlay && setNarrowOpen(false)}>{aside}</SidebarNavigateContext.Provider>
  )

  // The sidebar stays mounted while closed so it can slide out rather than vanish.
  return (
    <div ref={columns} className="flex gap-6">
      {wide ? (
        // In flow: the column's width animates and the toggle rides its right edge. The contents keep their width and
        // slide under that edge, so they don't rewrap mid-animation.
        <div
          className={cn(
            "sticky top-4 flex h-fit max-h-[calc(100vh-2rem)] shrink-0 flex-col gap-4 overflow-hidden transition-[width] duration-200 ease-in-out motion-reduce:transition-none",
            open ? "w-72" : "w-7",
          )}
        >
          <div className="flex justify-end">{inlineToggle}</div>
          <aside
            inert={!open}
            className={cn(
              "flex min-h-0 w-72 flex-col gap-4 self-end overflow-y-auto transition-opacity duration-200 ease-in-out motion-reduce:transition-none",
              open ? "opacity-100" : "opacity-0",
            )}
          >
            {content}
          </aside>
        </div>
      ) : (
        // Floating over the diff, so the diff gets the whole width.
        <>
          {!open &&
            inView &&
            toggle(
              "fixed bottom-[max(1rem,env(safe-area-inset-bottom))] left-4 z-20 size-11 rounded-full border-neutral-300 bg-white shadow-lg dark:border-neutral-700 dark:bg-neutral-950",
            )}
          <div
            aria-hidden
            className={cn(
              "fixed inset-0 z-30 bg-black/40 transition-opacity duration-200 ease-in-out motion-reduce:transition-none",
              open ? "opacity-100" : "pointer-events-none opacity-0",
            )}
          />
          <aside
            ref={ref}
            inert={!open}
            className={cn(
              "fixed inset-y-0 left-0 z-30 flex w-72 max-w-[85vw] flex-col gap-4 overflow-y-auto overscroll-contain border-r border-neutral-200 bg-white p-4 pb-[max(1rem,env(safe-area-inset-bottom))] shadow-lg transition-[translate,visibility] duration-200 ease-in-out motion-reduce:transition-none dark:border-neutral-800 dark:bg-neutral-950",
              open ? "translate-x-0" : "invisible -translate-x-full",
            )}
          >
            <div className="flex justify-end">{inlineToggle}</div>
            {content}
          </aside>
        </>
      )}
      {/* On a narrow screen, room at the end so the floating toggle doesn't cover the last lines. */}
      <div className={cn("min-w-0 flex-1", !wide && "pb-16")}>{children}</div>
    </div>
  )
}
