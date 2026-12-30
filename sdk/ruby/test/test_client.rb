# frozen_string_literal: true

$LOAD_PATH.unshift File.expand_path("../lib", __dir__)
require "minitest/autorun"
require "socket"
require "openlens"
require_relative "test_forget"

# A tiny HTTP server on a random port: POST bodies are recorded, GET /flags
# answers "beta" for admins. The block says how the nth batch is answered.
class FakeServer
  attr_reader :port, :posts, :check_ins, :subscriptions
  attr_writer :body

  def initialize(body = '{"accepted":1}', &answer)
    @body = body
    @answer = answer || ->(_n) { "200 OK" }
    @server = TCPServer.new("127.0.0.1", 0)
    @port = @server.addr[1]
    @posts = []
    @check_ins = []
    @subscriptions = []
    @thread = Thread.new { loop { handle(@server.accept) } }
  end

  def handle(sock)
    line = sock.gets.to_s
    headers = {}
    while (h = sock.gets) && h != "\r\n"
      k, v = h.split(":", 2)
      headers[k.downcase] = v.strip
    end
    method, path = line.split
    if method == "POST" && path.start_with?("/check-in/")
      @check_ins << [path, headers["x-openlens-key"]]
      reply(sock, "{}", @check_ins.size == 1 ? "200 OK" : "429 Too Many Requests")
    elsif method == "POST" && path.start_with?("/api/")
      body = JSON.parse(sock.read(headers["content-length"].to_i))
      @subscriptions << [path, headers["authorization"], headers["x-openlens-key"], body]
      reply(sock, "{}", @subscriptions.size == 1 ? "200 OK" : "422 Unprocessable Entity")
    elsif method == "POST"
      body = sock.read(headers["content-length"].to_i)
      @posts << [headers["x-openlens-key"], JSON.parse(body)]
      reply(sock, @body, @answer.call(@posts.size))
    else
      return reply(sock, "{}", "503 Service Unavailable") if path.include?("distinct_id=unread")

      flags = path.include?("role=admin") ? ["beta"] : []
      reply(sock, JSON.generate("flags" => flags))
    end
  ensure
    sock.close
  end

  def reply(sock, body, status = "200 OK")
    sock.write("HTTP/1.1 #{status}\r\nContent-Length: #{body.bytesize}\r\nConnection: close\r\n\r\n#{body}")
  end

  # The names of the events of each batch.
  def names
    @posts.map { |_, body| body["batch"].map { |e| e["event"] } }
  end

  def stop
    @thread.kill
    @server.close
  end
end

class ClientTest < Minitest::Test
  def test_batches_and_flags
    srv = FakeServer.new
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}/", key: "pk_t", release: "v9", flush_interval: 60)
    ol.identify("u1", role: "admin", seats: 12, display_name: "Lena Fischer")
    ol.capture("u1", "invoice_sent")
    ol.feature("u1", "export")
    ol.shutdown
    assert_equal 1, srv.posts.size
    key, body = srv.posts[0]
    assert_equal "pk_t", key
    assert_equal %w[$identify invoice_sent $feature], body["batch"].map { |e| e["event"] }
    assert_equal "admin", body["batch"][0]["properties"]["$role"]
    assert_equal 12, body["batch"][0]["properties"]["$seats"]
    assert_equal "Lena Fischer", body["batch"][0]["properties"]["$display_name"]
    assert_equal "v9", body["batch"][1]["properties"]["$release"]
    assert_equal "ruby", body["batch"][1]["properties"]["$lib"]
    assert ol.enabled?("beta", "u1", role: "admin")
    refute ol.enabled?("beta", "u2", role: "member")
  ensure
    srv&.stop
  end

  def test_ai_outcome_carries_labels_and_its_session
    srv = FakeServer.new
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}/", key: "pk_t", flush_interval: 60)
    ol.ai_outcome("u1", "summary", "edited", prompt_version: "v2", session_id: "s-1")
    ol.shutdown
    ev = srv.posts[0][1]["batch"][0]
    assert_equal "$ai_outcome", ev["event"]
    assert_equal "s-1", ev["session_id"]
    assert_equal "edited", ev["properties"]["$outcome"]
    assert_equal "v2", ev["properties"]["$prompt_version"]
    refute ev["properties"].key?("$model")
  ensure
    srv&.stop
  end

  def test_flushes_on_its_own_every_interval
    srv = FakeServer.new
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "pk_t", flush_interval: 0.1)
    ol.capture("u1", "x")
    deadline = Time.now + 5
    sleep 0.05 while srv.posts.empty? && Time.now < deadline
    refute_empty srv.posts, "sent by the background thread, before shutdown"
    ol.shutdown
  ensure
    srv&.stop
  end

  def test_a_flag_that_cannot_be_checked_is_off_and_reported
    srv = FakeServer.new
    errors = []
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "pk_t", on_error: ->(e) { errors << e },
                              flush_interval: 60)
    refute ol.enabled?("beta", "unread")
    assert_match(/503/, errors.first.message)
    ol.shutdown
  ensure
    srv&.stop
  end

  def test_never_raises_when_down
    errors = []
    ol = OpenLens::Client.new(host: "http://127.0.0.1:9", key: "pk_t", on_error: ->(e) { errors << e },
                              flush_interval: 60, timeout: 1)
    ol.capture("u1", "x")
    ol.shutdown
    refute ol.enabled?("beta", "u1")
    assert_operator errors.size, :>=, 1
  end

  def test_check_in_posts_the_slug_and_never_raises
    srv = FakeServer.new
    errors = []
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "pk_t", flush_interval: 60,
                              on_error: ->(e) { errors << e })
    assert ol.check_in("nightly-export", status: "error", ms: 1234.4, expect_every: 86_400)
    path, key = srv.check_ins[0]
    assert_equal "pk_t", key
    refute_includes path, "pk_t"
    uri = URI(path)
    assert_equal "/check-in/nightly-export", uri.path
    assert_equal({ "status" => "error", "ms" => "1234", "expectEvery" => "86400" }, URI.decode_www_form(uri.query).to_h)
    refute ol.check_in("nightly-export"), "a refusal is false"
    assert_operator errors.size, :>=, 1
    ol.shutdown
  ensure
    srv&.stop
  end

  def test_subscription_posts_with_the_token_and_never_raises
    srv = FakeServer.new
    errors = []
    opts = { host: "http://127.0.0.1:#{srv.port}", key: "pk_t", environment: "production", flush_interval: 60,
             on_error: ->(e) { errors << e } }
    ol = OpenLens::Client.new(**opts, token: "olt_t", project: "shop")
    change = { account: "acme", amount: 49.9, currency: "EUR", status: "active", seats: 3 }
    assert ol.subscription(**change)
    path, auth, key, body = srv.subscriptions[0]
    assert_equal ["/api/projects/shop/subscriptions", "Bearer olt_t"], [path, auth]
    assert_nil key
    assert_equal({ "account" => "acme", "amount" => 49.9, "currency" => "EUR", "status" => "active", "seats" => 3,
                   "environment" => "production" }, body)
    refute ol.subscription(**change), "a refusal is false"
    ol.shutdown
    bare = OpenLens::Client.new(**opts)
    refute bare.subscription(**change), "no token, nothing sent"
    bare.shutdown
    assert_equal [2, 2], [srv.subscriptions.size, errors.size]
  ensure
    srv&.stop
  end

  def test_the_subscription_token_is_in_no_error
    srv = FakeServer.new
    change = { account: "acme", amount: 1, currency: "EUR", status: "active" }
    opts = { host: "http://127.0.0.1:#{srv.port}", key: "pk_t", flush_interval: 60 }
    ["olt_a\nolt_b", "olt_a olt_b", "olt_é", " \n"].each do |token|
      told = []
      ol = OpenLens::Client.new(**opts, token: token, on_error: ->(e) { told << e })
      refute ol.subscription(**change)
      assert_equal 1, told.size
      assert_includes told[0].message, "token"
      refute_includes "#{told[0].full_message} #{told[0].cause.inspect}", "olt_"
    end
    assert_empty srv.subscriptions
    # As a secret read from a file is: with the line break at its end.
    assert OpenLens::Client.new(**opts, token: "olt_w\n").subscription(**change)
    assert_equal "Bearer olt_w", srv.subscriptions[0][1]
  ensure
    srv&.stop
  end

  def test_detects_the_host_commit
    sha = "0123456789abcdef0123456789abcdef01234567"
    assert_equal sha[0, 12], OpenLens.detect_release("RENDER_GIT_COMMIT" => "abc", "GITHUB_SHA" => sha)
    assert_equal "v12", OpenLens.detect_release("SOURCE_COMMIT" => " ", "HEROKU_SLUG_COMMIT" => "v12")
    assert_nil OpenLens.detect_release({})
    ENV["SOURCE_COMMIT"] = "deadbeef"
    assert_equal "deadbeef", OpenLens::Client.new(host: "http://x", key: "k", flush_interval: 60).instance_variable_get(:@release)
    assert_equal "v2", OpenLens::Client.new(host: "http://x", key: "k", release: "v2", flush_interval: 60).instance_variable_get(:@release)
  ensure
    ENV.delete("SOURCE_COMMIT")
  end

  def test_server_error_with_request_context
    srv = FakeServer.new
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "pk_t", flush_interval: 60)
    ctx = OpenLens.request_context("HTTP_TRACEPARENT" => "00-#{"a" * 32}-#{"b" * 16}-01", "HTTP_X_OPENLENS_SESSION" => "s1")
    err = begin
      raise KeyError, "entry 42"
    rescue KeyError => e
      e
    end
    ol.capture_exception(err, route: "/entries/:id", method: "get", **ctx)
    ol.capture_exception(err) # the same object is reported once
    10.times { ol.capture_exception(ArgumentError.new("same")) }
    ol.shutdown
    errs = srv.posts.flat_map { |_, b| b["batch"] }.select { |e| e["event"] == "$error" }
    first = errs[0]
    p = first["properties"]
    assert_equal ["$server", "s1"], [first["distinct_id"], first["session_id"]]
    assert_equal ["server", "KeyError", "/entries/:id", "GET", "a" * 32],
                 [p["$kind"], p["exception.type"], p["http.route"], p["http.request.method"], p["trace_id"]]
    assert_includes p["$source"], "test_client.rb:"
    assert_operator errs.count { |e| e["properties"]["$message"] == "ArgumentError: same" }, :<, 10
    assert_equal 1, errs.count { |e| e["properties"]["exception.type"] == "KeyError" }
  ensure
    srv&.stop
  end

  def test_crash_is_reported_and_still_fails
    srv = FakeServer.new
    code = "require 'openlens'; ol = OpenLens::Client.new(host: 'http://127.0.0.1:#{srv.port}', key: 'pk_t', " \
           "flush_interval: 60); ol.capture_uncaught; raise IndexError, 'crash'"
    ok = system(RbConfig.ruby, "-I", File.expand_path("../lib", __dir__), "-e", code, err: File::NULL)
    refute ok, "the process still fails"
    errs = srv.posts.flat_map { |_, b| b["batch"] }.select { |e| e["event"] == "$error" }
    assert_equal ["IndexError: crash"], errs.map { |e| e["properties"]["$message"] }
  ensure
    srv&.stop
  end

  def test_error_of_an_anonymous_person_names_nobody
    srv = FakeServer.new
    ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "pk_t", release: "v7", flush_interval: 60)
    ["$anonymous", "s1"].each do |session|
      ctx = OpenLens.request_context("HTTP_X_OPENLENS_SESSION" => session)
      ol.capture_exception(ArgumentError.new(session), distinct_id: "u7", route: "/entries/:id", **ctx)
    end
    ol.shutdown
    errs = srv.posts.flat_map { |_, b| b["batch"] }.select { |e| e["event"] == "$error" }
    assert_equal [["$server", nil], ["u7", "s1"]], errs.map { |e| [e["distinct_id"], e["session_id"]] }
    assert_equal ["/entries/:id", "v7"], errs[0]["properties"].values_at("http.route", "$release")
  ensure
    srv&.stop
  end

  def test_rejects_hostile_context
    assert_empty OpenLens.request_context("traceparent" => "00-#{"0" * 32}-#{"b" * 16}-01", "x-openlens-session" => "a b")
    assert_empty OpenLens.request_context("traceparent" => "ff-#{"a" * 32}-#{"b" * 16}-01")
  end

  def test_requires_host_and_key
    assert_raises(ArgumentError) { OpenLens::Client.new(host: "http://x", key: "") }
  end
end

# How events travel: one bad value, a server that is away, a fork and the
# shutdown.
class SendingTest < Minitest::Test
  def client(srv, **opts)
    OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "pk_t", flush_interval: 60, **opts)
  end

  def wait_until(seconds = 10)
    deadline = Time.now + seconds
    sleep 0.01 until yield || Time.now > deadline
  end

  def test_a_value_json_cannot_hold_costs_its_property_only
    srv = FakeServer.new
    errors = []
    ring = []
    ring << ring << ring
    itself = Class.new { def to_json(*) = JSON.generate("a" => self) }.new
    deep = 500.times.inject([]) { |inner, _| [inner] }
    cart = { items: [1, 2] }
    ol = client(srv, on_error: ->(e) { errors << e })
    ol.capture("u1", "before")
    ol.capture("u1", "paid",
               plan: :pro, at: Time.utc(2026, 12, 29, 10), day: Date.new(2026, 12, 29), cart: cart,
               raw: "caf\xC3\xA9".b, cut: "caf\xC3", latin: "caf\xE9".dup.force_encoding("ISO-8859-1"),
               nan: Float::NAN, huge: 10**400, ring: ring, deep: deep, itself: itself, broken: Class.new { def to_s = raise("no") }.new)
    cart[:items] << 3
    ol.capture("u1", "after \xFF")
    ol.shutdown
    assert_equal [["before", "paid", "after \uFFFD"]], srv.names
    p = srv.posts[0][1]["batch"][1]["properties"]
    assert_equal ["pro", "2026-12-29T10:00:00Z", "2026-12-29"], p.values_at("plan", "at", "day")
    assert_equal({ "items" => [1, 2] }, p["cart"], "as it was when it was captured")
    assert_equal ["café", "caf\uFFFD", "café"], p.values_at("raw", "cut", "latin")
    left_out = %w[nan huge ring deep itself broken]
    assert_empty left_out & p.keys
    assert_equal left_out.size, errors.size, "one report each"
  ensure
    srv&.stop
  end

  def test_what_the_server_would_refuse_is_said
    srv = FakeServer.new
    errors = []
    nested = ->(lists, inner) { lists.times.inject(inner) { |v, _| [v] } }
    ol = client(srv, on_error: ->(e) { errors << e.message })
    # The server counts a text as 1 and takes 10.
    ol.capture("u1", "deep", fits: nested.call(9, "x"), empty: nested.call(9, []), over: nested.call(10, "x"))
    # It takes 64 KB of properties, in UTF-8, without those it stores apart.
    room = 64 * 1024 - '{"$lib":"ruby","text":""}'.bytesize
    ol.capture("u1", "fits", "text" => "é" * (room / 2 - 1), "$role" => "r" * 2000)
    ol.capture("u1", "over", "text" => "é" * (room / 2 + 1))
    ol.capture("u1", "$feedback", "$text" => "a" * 100_000) # which it cuts itself
    ol.shutdown
    assert_equal [%w[deep fits $feedback]], srv.names
    deep = srv.posts[0][1]["batch"][0]["properties"]
    assert_equal [nested.call(9, "x"), nested.call(9, []), nil], deep.values_at("fits", "empty", "over")
    assert_equal 2, errors.size
    assert_match(/"over" of "deep" left out/, errors[0])
    assert_match(/"over" dropped: its properties pass 64 KB/, errors[1])
  ensure
    srv&.stop
  end

  def test_the_events_that_the_server_refuses_in_an_answer_200_are_counted
    srv = FakeServer.new('{"accepted":1,"rejected":[{"index":1,"reason":"distinct_id is too long"}]}')
    errors = []
    ol = client(srv, on_error: ->(e) { errors << e.message })
    ol.capture("u1", "a")
    ol.capture("a" * 300, "a")
    ol.shutdown
    assert_equal ["OpenLens: 1 events refused by the server"], errors
  ensure
    srv&.stop
  end

  def test_a_creation_day_is_a_time_the_server_reads
    srv = FakeServer.new
    ol = client(srv)
    ol.identify("u1", created_at: Date.new(2026, 12, 29))
    ol.identify("u1", created_at: Time.new(2026, 12, 29, 10, 0, 0, "+02:00"))
    ol.shutdown
    assert_equal ["2026-12-29T00:00:00Z", "2026-12-29T10:00:00+02:00"],
                 srv.posts[0][1]["batch"].map { |e| e["properties"]["$created_at"] }
  ensure
    srv&.stop
  end

  def test_a_full_queue_is_sent_without_holding_the_caller
    gate = Queue.new
    srv = FakeServer.new { |n| gate.pop if n == 1; "200 OK" }
    errors = []
    ol = client(srv, flush_at: 2, on_error: ->(e) { errors << e })
    ol.capture("u1", "a")
    ol.capture("u1", "b")
    wait_until { srv.posts.any? }
    # The server has not answered, and the caller is here.
    ol.capture("u1", "c")
    assert_equal [%w[a b]], srv.names, "sent before the interval"
    gate << true
    ol.shutdown
    assert_equal %w[a b c], srv.names.flatten, "nothing lost at the shutdown"
    assert_empty errors, "no caller waited for the answer"
  ensure
    srv&.stop
  end

  def test_events_are_kept_while_the_server_is_away
    ["500 Error", "503 Unavailable", "429 Too Many Requests"].each do |away|
      errors = []
      srv = FakeServer.new { |n| n <= 2 ? away : "200 OK" }
      ol = client(srv, flush_at: 2, on_error: ->(e) { errors << e })
      ol.capture("u1", "a")
      ol.capture("u1", "b")
      wait_until { errors.any? }
      ol.capture("u1", "c")
      ol.capture("u1", "d")
      sleep 0.1
      assert_equal 1, srv.posts.size, "not asked again at each event"
      ol.flush
      ol.flush
      ol.shutdown
      assert_equal 3, srv.posts.size
      assert_equal %w[a b c d], srv.names.last, "in order"
      uuids = srv.posts.map { |_, body| body["batch"].map { |e| e["uuid"] } }
      assert_equal uuids[0], uuids[2].first(2)
    ensure
      srv&.stop
    end
  end

  def test_what_the_server_refuses_is_dropped
    srv = FakeServer.new { |n| n == 1 ? "400 Bad Request" : "200 OK" }
    ol = client(srv)
    ol.capture("u1", "a")
    ol.flush
    ol.capture("u1", "b")
    ol.shutdown
    assert_equal [%w[a], %w[b]], srv.names
  ensure
    srv&.stop
  end

  def test_events_wait_when_something_else_answers_and_it_is_said_once
    moved = ->(status, location) { "#{status} Moved\r\nLocation: #{location}" }
    [[moved.call(301, "https://user:pw#{64.chr}lens.example.com/ol/capture?key=s3cr3t"), "",
      "HTTP 301, a redirect to https://lens.example.com/ol: "],
     [moved.call(302, "https://sso.example.com/login/user-42?next=s3cr3t"), "",
      "HTTP 302, a redirect to https://sso.example.com: "],
     [moved.call(307, "/login?next=s3cr3t"), "", "HTTP 307, a redirect to http://127.0.0.1:"],
     ["308 Moved", "", "HTTP 308, a redirect: "],
     ["200 OK", "<html>Sign in</html>", "HTTP 200, but not as OpenLens does"],
     ["200 OK", "{}", "HTTP 200, but not as OpenLens does"]].each do |other, body, said|
      status = other
      srv = FakeServer.new(body) { status }
      errors = []
      ol = client(srv, on_error: ->(e) { errors << e.message })
      ol.capture("u1", "a")
      ol.flush
      ol.capture("u1", "b")
      ol.flush
      assert_equal 1, errors.size, "said once"
      assert_includes errors[0], said
      refute_match(/s3cr3t|user|pw/, errors[0])
      status = "200 OK"
      srv.body = '{"accepted":1}'
      ol.flush
      assert_equal [%w[a], %w[a b], %w[a b]], srv.names, "kept, and sent when OpenLens answers"
      status = other
      srv.body = body
      ol.capture("u1", "c")
      ol.shutdown
      assert_equal 3, errors.size, "said again, with what is lost at the end"
      assert_match(/1 events not sent/, errors[2])
    ensure
      srv&.stop
    end
  end

  def test_an_app_without_a_handler_reads_in_its_log_once_that_something_else_answers
    [[nil, 1], [->(_e) {}, 0]].each do |on_error, lines|
      status = "503 Service Unavailable"
      moved = "307 Moved\r\nLocation: https://lens.example.com/ol/capture?key=s3cr3t"
      srv = FakeServer.new { status }
      ol = OpenLens::Client.new(host: "http://127.0.0.1:#{srv.port}", key: "k", flush_interval: 60, on_error: on_error)
      send_one = lambda do
        ol.capture("u1", "a")
        ol.flush
      end
      _, log = capture_io { send_one.call }
      assert_equal "", log, "any other error is silent"
      status = moved
      _, log = capture_io { 2.times { send_one.call } }
      assert_equal 3, srv.posts.size
      assert_equal lines, log.lines.size, "once for two sends"
      status = "200 OK"
      ol.flush
      status = moved
      _, again = capture_io { send_one.call }
      assert_equal lines, again.lines.size, "again after OpenLens answered"
      (log + again).each_line do |line|
        assert_includes line, "HTTP 307, a redirect to https://lens.example.com/ol: "
        refute_match(/s3cr3t|u1/, line)
      end
      status = "200 OK"
      ol.shutdown
    ensure
      srv&.stop
    end
  end

  def test_shutdown_starts_no_request_after_its_time_even_on_a_slow_server
    srv = FakeServer.new do
      sleep 0.4
      "200 OK"
    end
    errors = []
    ol = client(srv, flush_at: 2500, timeout: 0.5, on_error: ->(e) { errors << e })
    2500.times { ol.capture("u1", "a") }
    wait_until { srv.posts.any? }
    ol.shutdown
    # One in the first timeout, one started just before its end.
    assert_operator srv.posts.size, :<=, 2
    refute_empty errors
  end

  def test_a_burst_is_sent_whole_while_the_server_answers
    srv = FakeServer.new { sleep 0.01; "200 OK" }
    errors = []
    ol = client(srv, timeout: 30, on_error: ->(e) { errors << e })
    20_000.times { |i| ol.capture("u1", "e#{i}") }
    ol.shutdown
    assert_equal Array.new(20_000) { |i| "e#{i}" }, srv.names.flatten
    assert_empty errors
  ensure
    srv&.stop
  end

  def test_a_server_that_is_away_keeps_fewer_events
    srv = FakeServer.new { |n| n == 1 ? "503 Unavailable" : "200 OK" }
    errors = []
    ol = client(srv, flush_at: 100_000, timeout: 30, on_error: ->(e) { errors << e.message })
    most = OpenLens::MAX_AWAY
    text = "é" * 30_000
    (most + 5).times { |i| ol.capture("u1", "e#{i}", i > most - 30 ? { text: text } : {}) }
    ol.flush
    5.times { |i| ol.capture("u1", "e#{most + 5 + i}") }
    ol.shutdown
    sent = srv.names.drop(1).flatten
    assert_equal most, sent.size
    assert_equal ["e10", "e#{most + 9}"], [sent.first, sent.last], "the oldest go"
    assert(srv.posts.all? { |_, body| JSON.generate(body).bytesize < 1024 * 1024 })
    assert_equal 2, errors.count { |e| e.include?("5 events dropped") }
  ensure
    srv&.stop
  end

  def test_the_queue_has_a_bound_in_bytes
    errors = []
    ol = OpenLens::Client.new(host: "http://127.0.0.1:9", key: "pk_t", flush_at: 100_000, flush_interval: 60,
                              timeout: 1, on_error: ->(e) { errors << e.message })
    700.times { ol.capture("u1", "big", text: "x" * 60_000) }
    queue = ol.instance_variable_get(:@queue)
    assert_includes 31_900_000..32_000_000, queue.sum(&:bytesize)
    assert_equal queue.sum(&:bytesize), ol.instance_variable_get(:@bytes)
    ol.shutdown
    assert(errors.any? { |e| e.include?("events dropped") })
  end

  # Runs a script with a client `ol` of the server in a process of its own.
  def script(srv, code, out: File::NULL)
    setup = "require 'openlens'; ol = OpenLens::Client.new(host: 'http://127.0.0.1:#{srv.port}', key: 'pk_t', " \
            "flush_interval: 60, on_error: ->(e) { puts e.message }); "
    system(RbConfig.ruby, "-I", File.expand_path("../lib", __dir__), "-e", setup + code, out: out)
  end

  def test_a_script_that_ends_without_shutdown_sends_its_events
    srv = FakeServer.new
    assert script(srv, "1010.times { |i| ol.capture('u1', \"e\#{i}\") }")
    assert_equal Array.new(1010) { |i| "e#{i}" }, srv.names.flatten
    srv.posts.clear
    # Once, and an event captured after a shutdown too.
    assert script(srv, "at_exit { ol.capture('u1', 'c') }; ol.capture('u1', 'a'); ol.shutdown; ol.capture('u1', 'b')")
    assert_equal [%w[a], %w[b c]], srv.names
  ensure
    srv&.stop
  end

  def test_a_script_that_forks_sends_the_events_of_each_process_once
    skip "no fork on this system" unless Process.respond_to?(:fork)
    srv = FakeServer.new
    assert script(srv, "ol.capture('u1', 'parent'); Process.wait(fork { ol.capture('u1', 'child') }); fork { nil }; Process.wait")
    assert_equal %w[child parent], srv.names.flatten.sort
  ensure
    srv&.stop
  end

  def test_shutdown_works_in_a_signal_handler
    skip "no signals on this system" if Gem.win_platform?
    srv = FakeServer.new
    out, inlet = IO.pipe
    code = "trap('TERM') { ol.shutdown; $stdout.syswrite('handled'); exit! }; ol.capture('u1', 'a'); " \
           "Process.kill('TERM', Process.pid); sleep 20"
    script(srv, code, out: inlet)
    inlet.close
    assert_equal "handled", out.read
    assert_equal [%w[a]], srv.names
  ensure
    srv&.stop
  end

  def test_a_thread_that_ended_is_replaced
    srv = FakeServer.new
    ol = client(srv, flush_at: 2)
    ol.capture("u1", "a")
    ol.instance_variable_get(:@thread).kill.join
    ol.capture("u1", "b")
    wait_until { srv.posts.any? }
    assert_equal [%w[a b]], srv.names
    ol.shutdown
  ensure
    srv&.stop
  end

  def test_an_error_handler_may_capture_and_shut_down
    srv = FakeServer.new { "400 Bad Request" }
    calls = 0
    ol = client(srv, flush_at: 1, on_error: lambda { |_e|
      calls += 1
      ol.capture("u1", "noted")
      ol.shutdown
    })
    ol.capture("u1", "a")
    wait_until { calls.positive? }
    sleep 0.1
    assert_operator srv.posts.size, :<=, 2, "no request for each report"
    assert_operator calls, :<=, 2, "nor a report for each report"
    assert_equal Float::INFINITY, ol.instance_variable_get(:@deadline)
  ensure
    srv&.stop
  end

  def test_nothing_an_error_handler_does_stops_the_sdk
    srv = FakeServer.new { |n| n == 1 ? "503 Unavailable" : "200 OK" }
    calls = 0
    ol = client(srv, flush_at: 1, flush_interval: 0.2, on_error: lambda { |_e|
      calls += 1
      ol.flush
      raise "the handler's own"
    })
    ol.capture("u1", "a")
    wait_until { srv.posts.size == 2 }
    assert_equal [%w[a], %w[a]], srv.names, "the thread tried again"
    ol.shutdown
    assert_equal 1, calls
  ensure
    srv&.stop
  end

  def test_a_forked_process_sends_its_own_events_on_time_and_only_them
    skip "no fork on this system" unless Process.respond_to?(:fork)
    srv = FakeServer.new
    before = Thread.list.size
    ol = client(srv, flush_interval: 0.2)
    assert_equal before, Thread.list.size, "a client without events has no thread"
    ol.capture("u1", "parent")
    pid = fork do
      ol.capture("u1", "child")
      wait_until { ol.instance_variable_get(:@queue).empty? }
      ol.instance_variable_get(:@send_lock).synchronize { nil } # the request has its answer
    ensure
      exit!(0) # never back in the test runner
    end
    Process.wait(pid)
    # A worker that has captured nothing has nothing to send either.
    ol.capture("u1", "late")
    Process.wait(fork do
      ol.shutdown
    ensure
      exit!(0)
    end)
    ol.shutdown
    assert_equal %w[child late parent], srv.names.flatten.sort
  ensure
    srv&.stop
  end

  def test_the_error_of_a_wrong_host_does_not_quote_the_user
    errors = []
    ["http://lens example", "lens.example.com"].each do |host|
      ol = OpenLens::Client.new(host: host, key: "pk_t", flush_interval: 60, timeout: 1, on_error: ->(e) { errors << e })
      refute ol.enabled?("beta", "user-42", account: "acme")
    end
    assert_equal 2, errors.size
    refute_match(/user-42|acme/, errors.map(&:message).join)
  end
end
