import { useState } from "react"
import { Link } from "@/components/link"
import { linkButtonClass, smallButtonClass } from "@/components/ui"

/** Having your own coding agent write the guide instead, through Loupe's MCP server. */
export function AgentGuideHint({ pullUrl }: { pullUrl: string }) {
  const [copied, setCopied] = useState(false)
  const ask = `Write a Loupe guide to ${pullUrl}`

  return (
    <div className="flex flex-col gap-1.5 text-sm text-neutral-500">
      <p>Or ask your coding agent to write it:</p>
      <div className="flex items-center gap-2">
        <code
          className="min-w-0 flex-1 truncate rounded bg-neutral-100 px-1.5 py-0.5 text-xs dark:bg-neutral-900"
          title={ask}
        >
          {ask}
        </code>
        <button
          type="button"
          onClick={() => navigator.clipboard.writeText(ask).then(() => setCopied(true))}
          className={smallButtonClass}
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <p className="text-xs">
        It appears here when your agent is done.{" "}
        <Link href="/settings" className={linkButtonClass}>
          Connect an agent
        </Link>
      </p>
    </div>
  )
}
