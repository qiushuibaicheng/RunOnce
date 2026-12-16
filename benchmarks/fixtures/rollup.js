// Daily inventory changes, in integer units.
const fs = require('node:fs')
const rows = JSON.parse(fs.readFileSync('moves.json', 'utf8'))
const stock = new Map()
for (const {sku, delta} of rows) {
  if (!Number.isInteger(delta)) throw new TypeError('delta must be an integer')
  stock.set(sku, (stock.get(sku) || 0) + delta)
}
const result = JSON.stringify(Object.fromEntries(stock))
fs.writeFileSync('stock.json', result)
console.log(result)
