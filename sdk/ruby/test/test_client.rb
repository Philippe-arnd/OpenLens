# frozen_string_literal: true

$LOAD_PATH.unshift File.expand_path("../lib", __dir__)
require "minitest/autorun"
require "socket"
require "openlens"

# A tiny HTTP server on a random port: POST bodies are recorded, GET /flags
# answers "beta" for admins. The block says how the nth batch is answered.
class FakeServer
  attr_reader :port, :posts, :check_ins, :subscriptions

  def initialize(&answer)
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
      reply(sock, '{"accepted":1}', @answer.call(@posts.size))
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
    ol.identify("u1", role: "admin", seats: 12)
    ol.capture("u1", "invoice_sent")
    ol.feature("u1", "export")
    ol.shutdown
    assert_equal 1, srv.posts.size
    key, body = srv.posts[0]
    assert_equal "pk_t", key
    assert_equal %w[$identify invoice_sent $feature], body["batch"].map { |e| e["event"] }
    assert_equal "admin", body["batch"][0]["properties"]["$role"]
    assert_equal 12, body["batch"][0]["properties"]["$seats"]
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
    deep = 500.times.inject([]) { |inner, _| [inner] }
    cart = { items: [1, 2] }
    ol = client(srv, on_error: ->(e) { errors << e })
    ol.capture("u1", "before")
    ol.capture("u1", "paid",
               plan: :pro, at: Time.utc(2026, 12, 29, 10), day: Date.new(2026, 12, 29), cart: cart,
               raw: "caf\xC3\xA9".b, cut: "caf\xC3", latin: "caf\xE9".dup.force_encoding("ISO-8859-1"),
               nan: Float::NAN, huge: 10**400, ring: ring, deep: deep, broken: Class.new { def to_s = raise("no") }.new)
    cart[:items] << 3
    ol.capture("u1", "after \xFF")
    ol.shutdown
    assert_equal [["before", "paid", "after \uFFFD"]], srv.names
    p = srv.posts[0][1]["batch"][1]["properties"]
    assert_equal ["pro", "2026-12-29T10:00:00Z", "2026-12-29"], p.values_at("plan", "at", "day")
    assert_equal({ "items" => [1, 2] }, p["cart"], "as it was when it was captured")
    assert_equal ["café", "caf\uFFFD", "café"], p.values_at("raw", "cut", "latin")
    left_out = %w[nan huge ring deep broken]
    assert_empty left_out & p.keys
    assert_equal left_out.size, errors.size, "one report each"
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

  def test_the_queue_and_the_bodies_have_a_bound
    srv = FakeServer.new
    errors = []
    ol = client(srv, flush_at: 100_000, on_error: ->(e) { errors << e })
    text = "é" * 30_000
    (OpenLens::MAX_QUEUE + 10).times { |i| ol.capture("u1", "e#{i}", i > OpenLens::MAX_QUEUE - 30 ? { text: text } : {}) }
    ol.shutdown
    sent = srv.names.flatten
    assert_equal OpenLens::MAX_QUEUE, sent.size
    assert_equal ["e10", "e#{OpenLens::MAX_QUEUE + 9}"], [sent.first, sent.last], "the oldest go"
    assert(srv.posts.all? { |_, body| JSON.generate(body).bytesize < 1024 * 1024 })
    assert(errors.any? { |e| e.message.include?("dropped") })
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
