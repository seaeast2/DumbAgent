// A deterministic, local-only integration fixture. Never touches disk or the network.
const input = require("node:readline").createInterface({input: process.stdin, crlfDelay: Infinity});
const tools = [{
  name: "echo",
  description: "Return the supplied text.",
  inputSchema: {type:"object", properties:{text:{type:"string"}}, required:["text"], additionalProperties:false}
}];
input.on("line", line => {
  const request = JSON.parse(line);
  if (request.id === undefined) return;
  const reply = {jsonrpc:"2.0", id:request.id};
  switch (request.method) {
    case "server/discover":
      reply.result = {supportedVersions:["2026-07-28"], capabilities:{tools:{}}, serverInfo:{name:"test",version:"1"}};
      break;
    case "tools/list":
      reply.result = {tools};
      break;
    case "tools/call":
      if (request.params.name === "echo" && typeof request.params.arguments.text === "string")
        reply.result = {content:[{type:"text", text:request.params.arguments.text}]};
      else reply.error = {code:-32602,message:"Bad parameters"};
      break;
    default:
      reply.error = {code:-32601,message:"Unsupported request"};
  }
  process.stdout.write(JSON.stringify(reply)+"\n");
});
