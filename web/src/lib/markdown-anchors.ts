import type { Root } from 'hast'

import { visit } from 'unist-util-visit'

/** Give every rendered message its own heading and footnote destinations. */
export function scopeMarkdownAnchors(prefix: string) {
  return (tree: Root) => {
    visit(tree, 'element', ({ properties }) => {
      if (typeof properties.id === 'string') properties.id = prefix + properties.id
      if (typeof properties.href === 'string' && properties.href.startsWith('#'))
        properties.href = '#' + prefix + properties.href.slice(1)
      const labels = properties.ariaDescribedBy
      if (Array.isArray(labels)) properties.ariaDescribedBy = labels.map((id) => prefix + id)
    })
  }
}
