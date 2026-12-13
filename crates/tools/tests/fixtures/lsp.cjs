// Tiny JSON-RPC peer for local transport tests. It never reads files.
let pending = Buffer.alloc(0)
function send(id, result) {
  const data = JSON.stringify({ jsonrpc: '2.0', id, result })
  process.stdout.write('Content-Length: ' + Buffer.byteLength(data) + '\r\n\r\n' + data)
}
process.stdin.on('data', data => {
  pending = Buffer.concat([pending, data])
  while (true) {
    const split = pending.indexOf('\r\n\r\n')
    if (split < 0) return
    const size = Number(pending.subarray(0, split).toString().split(':')[1])
    if (pending.length < split + 4 + size) return
    const message = JSON.parse(pending.subarray(split+4,split+4+size).toString())
    pending = pending.subarray(split+4+size)
    if (message.method === 'initialize') send(message.id, {capabilities:{positionEncoding:'utf-16'}})
    if (message.method === 'textDocument/definition') {
      const {textDocument:{uri},position:start} = message.params
      const range = {start, end:{line:start.line,character:start.character+6}}
      send(message.id, [{uri,range}, {uri:new URL('../outside.rs',uri).href,range}, {uri:'https://invalid.test/outside',range}])
    }
  }
})
