// Keep browser session selection in step with the per-method server contract.
import { readFileSync, writeFileSync } from 'node:fs'

const spec = JSON.parse(readFileSync(new URL('../public/openapi.json', import.meta.url), 'utf8'))
const routes = []
for (const [path, operations] of Object.entries(spec.paths)) {
  for (const [method, operation] of Object.entries(operations)) {
    if (operation.security?.some((scheme) => Object.hasOwn(scheme, 'adminSession'))) {
      routes.push(method.toUpperCase() + ' ' + path)
    }
  }
}
writeFileSync(
  new URL('../src/lib/management-routes.json', import.meta.url),
  JSON.stringify(routes.sort(), null, 2) + '\n'
)
