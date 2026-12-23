import { useEffect, type ReactNode } from "react"
import { Link } from "@/components/link"
import { useVault, vault } from "@/lib/vault/store"

type LayoutProps = {
  title: string
  children: ReactNode
  aside?: ReactNode
  wide?: boolean
}

export function Layout({ title, children, aside, wide = false }: LayoutProps) {
  const state = useVault()
  const signedIn = state.status !== "loading" && state.status !== "signed_out"

  useEffect(() => {
    document.title = `${title} · Loupe`
  }, [title])

  return (
    <div className="min-h-screen">
      <header className="flex items-center justify-between border-b border-neutral-200 px-4 py-3 sm:px-6 dark:border-neutral-800">
        <Link href="/" className="font-semibold tracking-tight">
          loupe
        </Link>
        <div className="flex items-center gap-4 text-sm">
          {aside}
          <Link href="/settings" className="text-neutral-500 hover:text-neutral-900 dark:hover:text-neutral-100">
            Settings
          </Link>
          {signedIn && (
            <button
              type="button"
              onClick={() => void vault.signOut()}
              className="text-neutral-500 hover:text-neutral-900 dark:hover:text-neutral-100"
            >
              Sign out
            </button>
          )}
        </div>
      </header>
      <main className={wide ? "px-4 py-8 sm:px-6" : "mx-auto max-w-7xl px-4 py-8 sm:px-6"}>{children}</main>
    </div>
  )
}
