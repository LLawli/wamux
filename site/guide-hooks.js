// The hand-written parts of the Get started guide (#289): drawing the pairing
// QR and reacting to events. Everything else in the guide is generated; these
// two replace what the generators do with each reply of a server stream (see
// `hookOf` in languages.js). The requests they embed come from the caller, so
// the check validates them against the schema.
"use strict";

const WamuxGuideHooks = (() => {
  const S = typeof module !== "undefined" ? require("./snippets.js") : WamuxSnippets;
  const lines = (text) => text.split("\n");

  // ---- QR: PairWithQr replies are drawn, anything else is printed ------------

  const QR = {
    python: () => ({
      imports: ["import qrcode"],
      helpers: ["", "", "def draw(code: str) -> None:", '    print("\\033[2J\\033[H", end="")', "    qr = qrcode.QRCode()",
        "    qr.add_data(code)", "    qr.print_ascii(invert=True)"],
      each: ['if reply.WhichOneof("event") == "qr_code":', "    draw(reply.qr_code)", "else:",
        "    print(json_format.MessageToJson(reply))"],
    }),
    go: () => ({
      imports: ["os", "github.com/mdp/qrterminal/v3"],
      each: ['if code := reply.GetQrCode(); code != "" {', '\tfmt.Print("\\033[2J\\033[H")',
        "\tqrterminal.GenerateHalfBlock(code, qrterminal.L, os.Stdout)", "\tcontinue", "}",
        "fmt.Println(protojson.Format(reply))"],
    }),
    js: () => ({
      imports: ['const qrcode = require("qrcode-terminal");'],
      each: ["if (reply.qrCode) {", '  process.stdout.write("\\x1b[2J\\x1b[H");', "  qrcode.generate(reply.qrCode, { small: true });",
        "} else {", "  console.log(JSON.stringify(reply));", "}"],
    }),
    rust: () => ({
      imports: ["use pb::pairing_update::Event;"],
      helpers: ["", "fn draw(code: &str) -> Result<(), Box<dyn std::error::Error>> {",
        "    use qrcode::render::unicode::Dense1x2;",
        "    // Light modules on a dark terminal; swap the two colors on a light one.",
        "    let image = qrcode::QrCode::new(code)?",
        "        .render::<Dense1x2>()", "        .dark_color(Dense1x2::Light)", "        .light_color(Dense1x2::Dark)",
        "        .build();", '    println!("\\x1b[2J\\x1b[H{image}");', "    Ok(())", "}"],
      each: ["match &reply.event {", "    Some(Event::QrCode(code)) => draw(code)?,", '    _ => println!("{reply:#?}"),', "}"],
    }),
  };

  function qrShell({ socket, request }) {
    return [S.shellSocketLine(socket),
      `grpcurl -unix -plaintext -d ${S.shellQuote(JSON.stringify(request))} \\`,
      '  "$SOCK" wamux.v1.AccountService/PairWithQr \\', "  | jq --unbuffered -r '.qrCode // tojson' \\",
      "  | while read -r line; do", "      case \"$line\" in",
      '        "{"*) echo "$line" ;;                      # paired, or why pairing stopped',
      '        *) clear; qrencode -t ansiutf8 "$line" ;;  # a fresh QR to scan', "      esac", "    done"].join("\n");
  }

  // ---- code: PairWithCode replies print the code plainly ---------------------

  const CODE = {
    python: () => ({
      each: ['if reply.WhichOneof("event") == "pair_code":', '    print("Code:", reply.pair_code)', "else:",
        "    print(json_format.MessageToJson(reply))"],
    }),
    go: () => ({
      each: ['if code := reply.GetPairCode(); code != "" {', '\tfmt.Println("Code:", code)', "\tcontinue", "}",
        "fmt.Println(protojson.Format(reply))"],
    }),
    js: () => ({
      each: ["if (reply.pairCode) {", '  console.log("Code:", reply.pairCode);', "} else {",
        "  console.log(JSON.stringify(reply));", "}"],
    }),
    rust: () => ({
      imports: ["use pb::pairing_update::Event;"],
      each: ["match &reply.event {", '    Some(Event::PairCode(code)) => println!("Code: {code}"),',
        '    _ => println!("{reply:#?}"),', "}"],
    }),
  };

  function codeShell({ socket, request }) {
    return [S.shellSocketLine(socket),
      `grpcurl -unix -plaintext -d ${S.shellQuote(JSON.stringify(request))} \\`,
      '  "$SOCK" wamux.v1.AccountService/PairWithCode \\',
      `  | jq --unbuffered -r 'if .pairCode then "Code: " + .pairCode else tojson end'`].join("\n");
  }

  // ---- events: reply to a text that is not ours, report its DELIVERED receipt --

  function moduleOf(index, serviceName) {
    return S.moduleOf(index.services.find((s) => s.name === serviceName).file);
  }

  const EVENTS = {
    python: ({ index, reply }) => {
      const messaging = moduleOf(index, "MessagingService");
      const events = moduleOf(index, "EventService");
      return {
        imports: [`import ${messaging}_pb2`, `import ${messaging}_pb2_grpc`],
        consts: [`ANSWER = """`, ...lines(S.pretty(reply)), '"""'],
        setup: [`messaging = ${messaging}_pb2_grpc.MessagingServiceStub(channel)`, "pending = set()  # ids of our replies"],
        each: ['event = reply.WhichOneof("event")',
          'if event == "message" and not reply.message.key.from_me and reply.message.text:',
          "    # answer into the chat exactly as the message named it",
          `    answer = json_format.Parse(ANSWER, ${messaging}_pb2.SendTextRequest())`,
          "    answer.to.CopyFrom(reply.message.chat)", "    sent = messaging.SendText(answer)",
          "    pending.add(sent.key.id)",
          `elif event == "receipt" and reply.receipt.type == ${events}_pb2.RECEIPT_TYPE_DELIVERED:`,
          "    for message_id in reply.receipt.message_ids:", "        if message_id in pending:",
          '            print("delivered:", message_id)', "            pending.discard(message_id)"],
      };
    },
    go: ({ reply }) => ({
      consts: ["", `const answerJSON = \`${S.pretty(reply)}\``],
      helpers: ["", "func replyTo(chat *wamuxv1.Jid) (*wamuxv1.SendTextRequest, error) {",
        "\tanswer := &wamuxv1.SendTextRequest{}", "\tif err := protojson.Unmarshal([]byte(answerJSON), answer); err != nil {",
        "\t\treturn nil, err", "\t}", "\t// the chat exactly as the message named it", "\tanswer.To = chat", "\treturn answer, nil", "}"],
      setup: ["messaging := wamuxv1.NewMessagingServiceClient(conn)", "pending := map[string]bool{} // ids of our replies"],
      each: ['if message := reply.GetMessage(); message != nil && !message.GetKey().GetFromMe() && message.GetText() != "" {',
        "\tanswer, err := replyTo(message.GetChat())", "\tif err != nil {", "\t\tlog.Fatal(err)", "\t}",
        "\tsent, err := messaging.SendText(ctx, answer)", "\tif err != nil {", "\t\tlog.Fatal(err)", "\t}",
        "\tpending[sent.GetKey().GetId()] = true", "}",
        "if receipt := reply.GetReceipt(); receipt.GetType() == wamuxv1.ReceiptType_RECEIPT_TYPE_DELIVERED {",
        "\tfor _, id := range receipt.GetMessageIds() {", "\t\tif pending[id] {", '\t\t\tfmt.Println("delivered:", id)',
        "\t\t\tdelete(pending, id)", "\t\t}", "\t}", "}"],
    }),
    js: ({ reply }) => ({
      imports: ['const util = require("node:util");'],
      protoFiles: ["messaging.proto"],
      consts: [`const ANSWER = ${S.pretty(reply)};`],
      helpers: ["const pending = new Set(); // ids of our replies", "",
        "async function react(reply) {", "  const message = reply.message;",
        "  if (message && !message.key?.fromMe && message.text) {",
        "    // answer into the chat exactly as the message named it",
        "    const sent = await sendText({ ...ANSWER, to: message.chat });", "    pending.add(sent.key.id);", "  }",
        "  const receipt = reply.receipt;", '  if (receipt && receipt.type === "RECEIPT_TYPE_DELIVERED") {',
        "    for (const id of receipt.messageIds || []) {", '      if (pending.delete(id)) console.log("delivered:", id);',
        "    }", "  }", "}", ""],
      setup: ["const messaging = new wamux.MessagingService(SOCKET, grpc.credentials.createInsecure());",
        "const sendText = util.promisify(messaging.SendText.bind(messaging));",
        "// one reply at a time, so a receipt is never read before the send it answers",
        "let queue = Promise.resolve();", ""],
      each: ["queue = queue.then(() => react(reply)).catch((error) => {", "  console.error(error.message);",
        "  process.exitCode = 1;", "});"],
    }),
    rust: ({ index, reply }) => {
      const literal = lines(S.rustLiteral(index, "wamux.v1.SendTextRequest", reply));
      const answer = [`let mut answer = ${literal[0]}`, ...literal.slice(1)];
      answer[answer.length - 1] += ";";
      return {
        imports: ["use pb::event_envelope::Event;", "use pb::messaging_service_client::MessagingServiceClient;"],
        setup: ["let mut messaging = MessagingServiceClient::new(channel);",
          "let mut pending = std::collections::HashSet::new(); // ids of our replies"],
        each: ["match reply.event {", "    Some(Event::Message(message)) => {",
          "        let from_me = message.key.as_ref().is_some_and(|key| key.from_me);",
          "        if !from_me && !message.text.is_empty() {", ...answer.map((l) => `            ${l}`),
          "            // the chat exactly as the message named it", "            answer.to = message.chat;",
          "            let sent = messaging.send_text(answer).await?.into_inner();", "            if let Some(key) = sent.key {",
          "                pending.insert(key.id);", "            }", "        }", "    }",
          "    Some(Event::Receipt(receipt)) if receipt.r#type == pb::ReceiptType::Delivered as i32 => {",
          "        for id in &receipt.message_ids {", "            if pending.remove(id) {",
          '                println!("delivered: {id}");', "            }", "        }", "    }", "    _ => {}", "}"],
      };
    },
  };

  function eventsShell({ socket, subscribe, reply }) {
    const base = S.shellQuote(JSON.stringify(reply));
    return [S.shellSocketLine(socket), "PENDING=$(mktemp)  # ids of our replies", "",
      `grpcurl -unix -plaintext -d ${S.shellQuote(JSON.stringify(subscribe))} \\`,
      '  "$SOCK" wamux.v1.EventService/SubscribeEvents \\', "  | jq --unbuffered -c 'select(.message or .receipt)' \\",
      "  | while read -r event; do",
      "      # a text that is not ours: answer into the chat exactly as the message named it",
      "      chat=$(jq -c '.message | select(.key.fromMe != true and (.text // \"\") != \"\") | .chat' <<<\"$event\")",
      '      if [ -n "$chat" ]; then',
      `        body=$(jq -c --argjson to "$chat" '.to = $to' <<<${base})`,
      '        grpcurl -unix -plaintext -d "$body" "$SOCK" wamux.v1.MessagingService/SendText \\',
      '          | jq -r .key.id >>"$PENDING"', "      fi",
      "      # a DELIVERED receipt for one of our replies",
      "      jq -r 'select(.receipt.type == \"RECEIPT_TYPE_DELIVERED\") | .receipt.messageIds[]?' <<<\"$event\" \\",
      "        | while read -r id; do", '            grep -qxF "$id" "$PENDING" && echo "delivered: $id"', "          done",
      "    done"].join("\n");
  }

  /** The hook object for a generated language, or the whole shell block for grpcurl. */
  function hookFor(kind, lang, options) {
    const table = { qr: QR, code: CODE, events: EVENTS }[kind];
    return table[lang] ? table[lang](options) : null;
  }

  function shellFor(kind, options) {
    return { qr: qrShell, code: codeShell, events: eventsShell }[kind](options);
  }

  return { hookFor, shellFor };
})();

if (typeof module !== "undefined") module.exports = WamuxGuideHooks;
