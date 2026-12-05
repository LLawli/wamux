// grpcurl, Python, Go and JavaScript snippets (#280). Each one sends the
// request JSON as written: proto3 JSON is what grpcurl, protobuf's
// json_format, protojson and proto-loader all read, so the editor's text is
// the request in every language. Rust has no JSON parser in prost; it gets a
// struct literal from rust.js.
"use strict";

(() => {
  const S = typeof module !== "undefined" ? require("./snippets.js") : WamuxSnippets;

  // A call may carry `call.hook` (the Get started guide): the lines that replace
  // what a server stream does with each reply, plus what they need. All are
  // arrays of lines (Go: `imports` are package paths), indented relative to
  // their own block: imports, consts, helpers (module level), setup (before
  // the stream is read), each (per reply, the reply is `reply`), protoFiles (JS).
  const hookOf = (call) => ({ imports: [], consts: [], helpers: [], setup: [], each: [], protoFiles: [], ...call.hook });
  const indented = (lines, pad) => lines.map((l) => (l ? `${pad}${l}` : l));

  function socketArg(socket) {
    if (S.isDynamicSocket(socket)) return '"$SOCK"';
    return /^[\w./-]+$/.test(socket) ? socket : S.shellQuote(socket);
  }

  // gRPC dials neither $HOME nor a relative path, so the client resolves it first.
  const RESOLVE_NOTE = "gRPC expands neither $HOME nor a relative path, so resolve it here.";

  // ---- grpcurl -------------------------------------------------------------

  function grpcurl(call) {
    const target = `${call.service.fullName}/${call.method.name}`;
    const tail = `${socketArg(call.socket)} ${target}`;
    const head = S.isDynamicSocket(call.socket) ? [S.shellSocketLine(call.socket)] : [];
    if (call.shape === "bidi") return `${[...head, ...grpcurlBidi(call, tail)].join("\n")}\n`;
    if (call.shape !== "client") {
      const send = `grpcurl -unix -plaintext -d ${S.shellQuote(S.pretty(call.request))} \\\n  ${tail}`;
      return `${[...head, send].join("\n")}\n`;
    }
    const lines = [...head, "{", `  echo ${S.shellQuote(JSON.stringify(call.request))}`];
    if (call.parts) {
      const wrap = `s/.*/{"${call.parts.chunk.jsonName}":"&"}/`;
      lines.push(`  base64 -w ${S.BASE64_LINE} ${S.mediaFileOf(call)} | sed '${wrap}'`);
    }
    lines.push(`} | grpcurl -unix -plaintext -d @ ${tail}`);
    return `${lines.join("\n")}\n`;
  }

  // `cat` keeps the sending side open for further messages typed by hand;
  // ending the input (Ctrl-D) only stops sending, the replies keep coming.
  function grpcurlBidi(call, tail) {
    const lines = ["# Type further requests, one JSON per line. Ctrl-D stops sending; replies go on.",
      "{", `  echo ${S.shellQuote(JSON.stringify(call.request))}`];
    if (call.parts) {
      const file = S.shellQuote(S.partFileOf(call));
      const member = call.parts.chunk.jsonName;
      lines.push(`  if [ -f ${file} ]; then`,
        `    printf '{"${member}":"%s"}\\n' "$(base64 < ${file} | tr -d '\\n')"`, "  fi");
    }
    lines.push("  cat", `} | grpcurl -unix -plaintext -d @ ${tail}`);
    return lines;
  }

  // ---- Python --------------------------------------------------------------

  function pyString(text) {
    if (!text.includes('"""') && !text.includes("\\")) return `"""\n${text}\n"""`;
    return JSON.stringify(text);
  }

  function pyClass(call, fullName) {
    const message = S.messageOf(call.index, fullName);
    return `${S.moduleOf(message.file)}_pb2.${S.localPath(fullName).join(".")}`;
  }

  function pyImports(call) {
    const modules = new Set([S.moduleOf(call.service.file), S.moduleOf(call.input.file)]);
    const lines = [...modules].sort().map((m) => `import ${m}_pb2`);
    lines.push(`import ${S.moduleOf(call.service.file)}_pb2_grpc`, ...hookOf(call).imports);
    return lines.sort().join("\n");
  }

  function pySocketLines(call) {
    if (!S.isDynamicSocket(call.socket)) return [`SOCKET = ${JSON.stringify(`unix://${call.socket}`)}`];
    return [`SOCKET_PATH = ${JSON.stringify(call.socket)}`, `# ${RESOLVE_NOTE}`,
      'SOCKET = "unix:" + os.path.abspath(os.path.expandvars(SOCKET_PATH))'];
  }

  function pyCall(call) {
    const rpc = `stub.${call.method.name}`;
    const print = "print(json_format.MessageToJson(reply))";
    if (call.shape === "server") {
      const { setup, each } = hookOf(call);
      return [...setup, `for reply in ${rpc}(request):`, ...indented(each.length ? each : [print], "    ")];
    }
    if (call.shape === "client") return [`reply = ${rpc}(frames())`, print];
    if (call.shape === "bidi") {
      return ["outbox = queue.Queue()  # outbox.put(message) sends more on the open stream", "try:",
        `    for reply in ${rpc}(frames(outbox)):`, `        ${print}`, "finally:",
        "    outbox.put(None)  # releases the sending side once the stream is over"];
    }
    return [`reply = ${rpc}(request)`, print];
  }

  function pyFrames(call) {
    const cls = pyClass(call, call.method.inputType);
    const lines = ["", "", "def frames():", `    yield json_format.Parse(REQUEST, ${cls}())`];
    if (call.parts) {
      lines.push(`    with open(MEDIA_FILE, "rb") as media:`, "        while chunk := media.read(CHUNK_SIZE):",
        `            yield ${cls}(${call.parts.chunk.name}=chunk)`);
    }
    return lines;
  }

  // The request first, then whatever the caller queues: the generator only
  // returns, and so only closes the sending side, on None.
  function pyBidiFrames(call) {
    const cls = pyClass(call, call.method.inputType);
    const lines = ["", "", "def frames(outbox):", `    yield json_format.Parse(REQUEST, ${cls}())`];
    if (call.parts) {
      lines.push("    if os.path.exists(PART_FILE):", '        with open(PART_FILE, "rb") as part:',
        `            yield ${cls}(${call.parts.chunk.name}=part.read())  # the whole file, one message`);
    }
    lines.push("    yield from iter(outbox.get, None)");
    return lines;
  }

  function pyStdlib(call) {
    const modules = [];
    if (S.isDynamicSocket(call.socket) || (call.shape === "bidi" && call.parts)) modules.push("import os");
    if (call.shape === "bidi") modules.push("import queue");
    return modules.length ? [...modules, ""] : [];
  }

  function pyRequestFrames(call) {
    if (call.shape === "client") return pyFrames(call);
    return call.shape === "bidi" ? pyBidiFrames(call) : [];
  }

  function python(call) {
    const streamed = call.shape === "client" || call.shape === "bidi";
    const stdlib = pyStdlib(call);
    const head = [...stdlib, "import grpc", "from google.protobuf import json_format", "", pyImports(call), "",
      ...pySocketLines(call),
      "# grpcio sends the socket path as :authority and the daemon resets the stream",
      "# (RST_STREAM, PROTOCOL_ERROR); any plain host name works.",
      'OPTIONS = [("grpc.default_authority", "localhost")]'];
    if (call.shape === "client" && call.parts) head.push(`MEDIA_FILE = "${S.mediaFileOf(call)}"`, `CHUNK_SIZE = ${S.CHUNK_SIZE}`);
    if (call.shape === "bidi" && call.parts) head.push(`PART_FILE = ${JSON.stringify(S.partFileOf(call))}`);
    head.push(`REQUEST = ${pyString(S.pretty(call.request))}`, ...hookOf(call).consts);
    const body = ["", "", "def main() -> None:", "    with grpc.insecure_channel(SOCKET, options=OPTIONS) as channel:",
      `        stub = ${S.moduleOf(call.service.file)}_pb2_grpc.${call.service.name}Stub(channel)`];
    if (!streamed) body.push(`        request = json_format.Parse(REQUEST, ${pyClass(call, call.method.inputType)}())`);
    body.push(...pyCall(call).map((l) => `        ${l}`));
    const tail = ["", "", 'if __name__ == "__main__":', "    main()"];
    const helpers = hookOf(call).helpers;
    return `${[...head, ...pyRequestFrames(call), ...helpers, ...body, ...tail].join("\n")}\n`;
  }

  // ---- Go ------------------------------------------------------------------

  function goString(text) {
    return text.includes("`") ? JSON.stringify(text) : `\`${text}\``;
  }

  function goType(fullName) {
    return `wamuxv1.${S.localPath(fullName).join("_")}`;
  }

  function goImports(call) {
    const std = new Set(["context", "fmt", "log"]);
    if (call.shape !== "unary") ["errors", "io"].forEach((p) => std.add(p));
    if ((call.shape === "client" || call.shape === "bidi") && call.parts) std.add("os");
    if (S.isDynamicSocket(call.socket)) ["os", "path/filepath"].forEach((p) => std.add(p));
    const ext = new Set(["google.golang.org/grpc", "google.golang.org/grpc/credentials/insecure",
      "google.golang.org/protobuf/encoding/protojson"]);
    // A path whose first element has a dot is a module; the rest is the standard library.
    for (const path of hookOf(call).imports) (path.split("/")[0].includes(".") ? ext : std).add(path);
    const own = `wamuxv1 "${S.GO_PACKAGE}"`;
    const quoted = (set) => [...set].sort().map((p) => `\t"${p}"`);
    return ["import (", ...quoted(std), "", ...quoted(ext), "", `\t${own}`, ")"];
  }

  function goCall(call) {
    const rpc = `client.${call.method.name}`;
    if (call.shape === "unary") {
      return [`reply, err := ${rpc}(ctx, req)`, "if err != nil {", "\tlog.Fatal(err)", "}",
        "fmt.Println(protojson.Format(reply))"];
    }
    if (call.shape === "server") {
      const { setup, each } = hookOf(call);
      return [`stream, err := ${rpc}(ctx, req)`, "if err != nil {", "\tlog.Fatal(err)", "}", ...setup, "for {",
        "\treply, err := stream.Recv()", "\tif errors.Is(err, io.EOF) {", "\t\tbreak", "\t}",
        "\tif err != nil {", "\t\tlog.Fatal(err)", "\t}",
        ...indented(each.length ? each : ["fmt.Println(protojson.Format(reply))"], "\t"), "}"];
    }
    return call.shape === "bidi" ? goBidiStream(call, rpc) : goClientStream(call, rpc);
  }

  // CloseSend is never called: the stream stays open both ways until the
  // daemon ends it.
  function goBidiStream(call, rpc) {
    const send = (value) => [`if err := ignoreEOF(stream.Send(${value})); err != nil {`, "\tlog.Fatal(err)", "}"];
    const lines = [`stream, err := ${rpc}(ctx)`, "if err != nil {", "\tlog.Fatal(err)", "}", ...send("req")];
    if (call.parts) {
      const outer = goType(call.method.inputType);
      const member = S.goCamel(call.parts.chunk.name);
      const frame = `&${outer}{${S.goCamel(call.parts.oneof)}: &${outer}_${member}{${member}: part}}`;
      lines.push("// The whole file is one message.", "if part, err := os.ReadFile(partFile); err == nil {",
        ...indented(send(frame), "\t"), "} else if !errors.Is(err, os.ErrNotExist) {", "\tlog.Fatal(err)", "}");
    }
    return [...lines, "// stream.Send more messages from here or from one other goroutine.", "for {",
      "\treply, err := stream.Recv()", "\tif errors.Is(err, io.EOF) {", "\t\tbreak", "\t}",
      "\tif err != nil {", "\t\tlog.Fatal(err)", "\t}", "\tfmt.Println(protojson.Format(reply))", "}"];
  }

  function goClientStream(call, rpc) {
    const send = call.parts ? "sendFrames(stream, req)" : "ignoreEOF(stream.Send(req))";
    return [`stream, err := ${rpc}(ctx)`, "if err != nil {", "\tlog.Fatal(err)", "}",
      `if err := ${send}; err != nil {`, "\tlog.Fatal(err)", "}", "reply, err := stream.CloseAndRecv()",
      "if err != nil {", "\tlog.Fatal(err)", "}", "fmt.Println(protojson.Format(reply))"];
  }

  // Helpers after main for a client stream. io.EOF from Send means the daemon
  // already answered (an error before the last chunk): CloseAndRecv has why.
  function goHelpers(call) {
    if (call.shape === "server") return hookOf(call).helpers;
    if (call.shape === "unary") return [];
    const eof = ["", "func ignoreEOF(err error) error {", "\tif errors.Is(err, io.EOF) {", "\t\treturn nil", "\t}",
      "\treturn err", "}"];
    if (call.shape === "bidi" || !call.parts) return eof;
    const outer = goType(call.method.inputType);
    const member = S.goCamel(call.parts.chunk.name);
    const frame = `&${outer}{${S.goCamel(call.parts.oneof)}: &${outer}_${member}{${member}: buf[:n]}}`;
    const streamType = `wamuxv1.${call.service.name}_${call.method.name}Client`;
    return ["", `func sendFrames(stream ${streamType}, header *${outer}) error {`,
      "\tif err := stream.Send(header); err != nil {", "\t\treturn ignoreEOF(err)", "\t}",
      "\tmedia, err := os.Open(mediaFile)", "\tif err != nil {", "\t\treturn err", "\t}", "\tdefer media.Close()",
      `\tbuf := make([]byte, ${S.CHUNK_SIZE})`, "\tfor {", "\t\tn, err := media.Read(buf)", "\t\tif n > 0 {",
      `\t\t\tif err := stream.Send(${frame}); err != nil {`, "\t\t\t\treturn ignoreEOF(err)", "\t\t\t}", "\t\t}",
      "\t\tif errors.Is(err, io.EOF) {", "\t\t\treturn nil", "\t\t}", "\t\tif err != nil {", "\t\t\treturn err",
      "\t\t}", "\t}", "}", ...eof];
  }

  // The lines that put the dialed target in `socket`.
  function goSocket(call) {
    if (!S.isDynamicSocket(call.socket)) return { consts: [`const socket = ${JSON.stringify(`unix://${call.socket}`)}`], dial: [] };
    return {
      consts: [`// ${RESOLVE_NOTE}`, `const socketPath = ${JSON.stringify(call.socket)}`],
      dial: ["absolute, err := filepath.Abs(os.ExpandEnv(socketPath))", "if err != nil {", "\tlog.Fatal(err)", "}",
        'socket := "unix:" + absolute'],
    };
  }

  function go(call) {
    const target = goSocket(call);
    const consts = [...target.consts];
    if (call.shape === "client" && call.parts) consts.push(`const mediaFile = "${S.mediaFileOf(call)}"`);
    if (call.shape === "bidi" && call.parts) consts.push(`const partFile = ${JSON.stringify(S.partFileOf(call))}`);
    consts.push(`const request = ${goString(S.pretty(call.request))}`, ...hookOf(call).consts);
    const body = [...target.dial,
      "conn, err := grpc.NewClient(socket, grpc.WithTransportCredentials(insecure.NewCredentials()))",
      "if err != nil {", "\tlog.Fatal(err)", "}", "defer conn.Close()",
      `client := wamuxv1.New${call.service.name}Client(conn)`, "ctx := context.Background()", "",
      `req := &${goType(call.method.inputType)}{}`, "if err := protojson.Unmarshal([]byte(request), req); err != nil {",
      "\tlog.Fatal(err)", "}", ...goCall(call)];
    const main = ["func main() {", ...body.map((l) => (l ? `\t${l}` : "")), "}"];
    const lines = ["package main", "", ...goImports(call), "", ...consts, "", ...main, ...goHelpers(call)];
    return `${lines.join("\n")}\n`;
  }

  // ---- JavaScript ----------------------------------------------------------

  function jsSocketLines(call, dynamic) {
    if (!dynamic) return [`const SOCKET = ${JSON.stringify(`unix://${call.socket}`)};`];
    return [`const SOCKET_PATH = ${JSON.stringify(call.socket)};`, `// ${RESOLVE_NOTE}`,
      'const SOCKET = `unix:${path.resolve(SOCKET_PATH.replace("$HOME", os.homedir()))}`;'];
  }

  function jsHead(call) {
    const hook = hookOf(call);
    const dynamic = S.isDynamicSocket(call.socket);
    const lines = ['const grpc = require("@grpc/grpc-js");', 'const protoLoader = require("@grpc/proto-loader");', ...hook.imports];
    if ((call.shape === "client" || call.shape === "bidi") && call.parts) lines.unshift('const fs = require("node:fs");');
    if (dynamic) lines.unshift('const os = require("node:os");', 'const path = require("node:path");');
    lines.push("", `const PROTO_DIR = "${S.PROTO_DIR}";`, ...jsSocketLines(call, dynamic));
    if (call.shape === "client" && call.parts) lines.push(`const MEDIA_FILE = "${S.mediaFileOf(call)}";`);
    if (call.shape === "bidi" && call.parts) lines.push(`const PART_FILE = ${JSON.stringify(S.partFileOf(call))};`);
    const files = [call.service.file, ...hook.protoFiles];
    const loaded = files.length > 1 ? `[${files.map((f) => `"${f}"`).join(", ")}]` : `"${files[0]}"`;
    lines.push(`const REQUEST = ${S.pretty(call.request)};`, ...hook.consts, "",
      `const definition = protoLoader.loadSync(${loaded}, {`,
      "  includeDirs: [PROTO_DIR],", "  longs: String,", "  enums: String,", "  bytes: String,", "  oneofs: true,", "});",
      `const wamux = grpc.loadPackageDefinition(definition).${call.service.fullName.split(".").slice(0, -1).join(".")};`,
      `const client = new wamux.${call.service.name}(SOCKET, grpc.credentials.createInsecure());`, "",
      ...hook.helpers, ...hook.setup);
    return lines;
  }

  function jsCall(call) {
    const rpc = `client.${call.method.name}`;
    if (call.shape === "unary") {
      return [`${rpc}(REQUEST, (error, reply) => {`, "  client.close();", "  if (error) {",
        "    console.error(error.message);", "    process.exitCode = 1;", "    return;", "  }",
        "  console.log(JSON.stringify(reply, null, 2));", "});"];
    }
    if (call.shape === "server") {
      const each = hookOf(call).each;
      const onData = each.length ? ['call.on("data", (reply) => {', ...indented(each, "  "), "});"]
        : ['call.on("data", (reply) => console.log(JSON.stringify(reply)));'];
      return [`const call = ${rpc}(REQUEST);`, ...onData,
        'call.on("error", (error) => {', "  console.error(error.message);", "  process.exitCode = 1;", "});",
        'call.on("end", () => client.close());'];
    }
    return call.shape === "bidi" ? jsBidiStream(call, rpc) : jsClientStream(call, rpc);
  }

  // `call.end()` waits for the daemon to end the stream: until then
  // `call.write` can send more.
  function jsBidiStream(call, rpc) {
    const lines = [`const call = ${rpc}();`, 'call.on("data", (reply) => console.log(JSON.stringify(reply)));',
      'call.on("error", (error) => {', "  console.error(error.message);", "  process.exitCode = 1;", "});",
      'call.on("end", () => call.end());', 'call.on("status", () => client.close());', "call.write(REQUEST);"];
    if (call.parts) {
      lines.push("// The whole file is one message.", "if (fs.existsSync(PART_FILE)) {",
        `  call.write({ ${call.parts.chunk.jsonName}: fs.readFileSync(PART_FILE) });`, "}");
    }
    return lines;
  }

  function jsClientStream(call, rpc) {
    const lines = ["function sendFrames() {", "  return new Promise((resolve, reject) => {"];
    if (!call.parts) {
      lines.push(`    const call = ${rpc}((error, reply) => (error ? reject(error) : resolve(reply)));`,
        "    call.write(REQUEST);", "    call.end();");
    } else {
      lines.push(`    const media = fs.createReadStream(MEDIA_FILE, { highWaterMark: ${S.CHUNK_SIZE} });`,
        `    const call = ${rpc}((error, reply) => {`, "      media.destroy();",
        "      if (error) reject(error);", "      else resolve(reply);", "    });", "    call.write(REQUEST);",
        '    media.on("data", (chunk) => {', `      if (!call.write({ ${call.parts.chunk.jsonName}: chunk })) {`,
        "        media.pause();", '        call.once("drain", () => media.resume());', "      }", "    });",
        '    media.on("end", () => call.end());', '    media.on("error", (error) => {', "      call.cancel();",
        "      reject(error);", "    });");
    }
    lines.push("  });", "}", "", "sendFrames()", "  .then((reply) => console.log(JSON.stringify(reply, null, 2)))",
      "  .catch((error) => {", "    console.error(error.message);", "    process.exitCode = 1;", "  })",
      "  .finally(() => client.close());");
    return lines;
  }

  function javascript(call) {
    return `${[...jsHead(call), ...jsCall(call)].join("\n")}\n`;
  }

  // ---- getting the stubs -----------------------------------------------------

  const CLONE = "git clone https://github.com/LLawli/wamux";

  function grpcurlStubs(call) {
    const sock = S.isDynamicSocket(call.socket) ? [S.shellSocketLine(call.socket)] : [];
    return [`# Reflection is on by default (enable_reflection). With it off, load the protos:`,
      `${CLONE}`, ...sock, `grpcurl -unix -plaintext -import-path ${S.PROTO_DIR} -proto ${call.service.file} \\`,
      `  -d '{}' ${socketArg(call.socket)} ${call.service.fullName}/${call.method.name}`].join("\n");
  }

  function pythonStubs() {
    return [CLONE, "pip install grpcio grpcio-tools",
      `python -m grpc_tools.protoc -I ${S.PROTO_DIR} --python_out=. --grpc_python_out=. ${S.PROTO_DIR}/*.proto`]
      .join("\n");
  }

  // The protos carry no go_package, so each file is mapped to one package.
  function goStubs() {
    return [CLONE, `go mod init ${S.GO_PACKAGE.split("/").slice(0, -1).join("/")}`,
      "go install google.golang.org/protobuf/cmd/protoc-gen-go@latest",
      "go install google.golang.org/grpc/cmd/protoc-gen-go-grpc@latest",
      "go get google.golang.org/grpc google.golang.org/protobuf", `PKG=${S.GO_PACKAGE}`, "MAP=",
      `for f in ${S.PROTO_DIR}/*.proto; do`, '  b=$(basename "$f")',
      '  MAP="$MAP --go_opt=M$b=$PKG --go-grpc_opt=M$b=$PKG"', "done", "mkdir -p wamuxv1",
      `protoc -I ${S.PROTO_DIR} --go_out=wamuxv1 --go_opt=paths=source_relative \\`,
      `  --go-grpc_out=wamuxv1 --go-grpc_opt=paths=source_relative $MAP ${S.PROTO_DIR}/*.proto`].join("\n");
  }

  function jsStubs() {
    return [CLONE, "npm install @grpc/grpc-js @grpc/proto-loader",
      "# No generated code: proto-loader reads the .proto files at run time (PROTO_DIR)."].join("\n");
  }

  S.STUBS = { grpcurl: grpcurlStubs, python: pythonStubs, go: goStubs, js: jsStubs };
  S.GENERATORS.grpcurl = grpcurl;
  S.GENERATORS.python = python;
  S.GENERATORS.go = go;
  S.GENERATORS.js = javascript;
})();
