# frozen_string_literal: true

require "minitest/autorun"
require "socket"
require "openlens"

# Erasing a person (D-300, D-301, D-320): the one call whose outcome the app
# must learn. Run by test_client.rb.
class ForgetTest < Minitest::Test
  TOKEN = "olt_s3cr3t"
  DONE = ["200 OK", {}, '{"done":true}'].freeze

  # Gives each answer (status, headers, body; nil: it hangs up) in turn, the
  # last one again and again.
  class Server
    attr_reader :calls

    def initialize(*answers)
      @calls = []
      @server = TCPServer.new("127.0.0.1", 0)
      @thread = Thread.new { loop { handle(@server.accept, answers) } }
    end

    def host
      "http://127.0.0.1:#{@server.addr[1]}"
    end

    def handle(sock, answers)
      verb, path = sock.gets.to_s.split
      headers = {}
      while (h = sock.gets) && h != "\r\n"
        k, v = h.split(":", 2)
        headers[k.downcase] = v.strip
      end
      @calls << [verb, path, headers]
      status, more, body = answers[[@calls.size, answers.size].min - 1]
      return unless status

      lines = more.map { |k, v| "#{k}: #{v}\r\n" }.join
      length = status.start_with?("204") ? "" : "Content-Length: #{body.bytesize}\r\n"
      sock.write("HTTP/1.1 #{status}\r\n#{lines}#{length}Connection: close\r\n\r\n#{body}")
    ensure
      sock.close
    end

    def stop
      @thread.kill
      @server.close
    end
  end

  def with(*answers)
    srv = Server.new(*answers)
    yield srv
  ensure
    srv&.stop
  end

  # A client whose clock goes forward by what it waits, at once.
  def client(host, **opts)
    ol = OpenLens::Client.new(host: host, key: "pk_t", project: "shop", erase_token: TOKEN,
                              on_error: ->(e) { flunk("the caller has the error, not on_error: #{e.message}") }, **opts)
    now = 0
    waits = []
    ol.define_singleton_method(:clock) { now }
    ol.define_singleton_method(:nap) do |seconds|
      waits << seconds
      now += seconds
    end
    [ol, waits]
  end

  def refusal(&block)
    assert_raises(OpenLens::ForgetError, &block)
  end

  def test_it_names_the_person_in_one_segment_and_sends_the_erase_token_only
    odd = "a/b c?d#e&f=%+é!'()*:;,@$[]"
    with(DONE) do |srv|
      ol, = client("#{srv.host}/", token: "olt_w", erase_token: "#{TOKEN}\n")
      assert_equal true, ol.forget(" #{odd} ")
      ol.forget(42, :withdraw)
      assert_equal %w[DELETE DELETE], srv.calls.map(&:first)
      m = %r{\A/api/projects/shop/people/([A-Za-z0-9_.~%-]+)/forget\?reason=leave\z}.match(srv.calls[0][1])
      refute_nil m, srv.calls[0][1]
      assert_equal odd, URI.decode_www_form_component(m[1]), "without the spaces around, as in an event"
      assert_equal "/api/projects/shop/people/42/forget?reason=withdraw", srv.calls[1][1]
      srv.calls.each do |_, _, headers|
        assert_equal "Bearer #{TOKEN}", headers["authorization"]
        assert_nil headers["x-openlens-key"]
      end
    end
  end

  def test_it_sends_the_same_call_again_until_it_is_done
    answers = [["503 Later", { "Retry-After" => "60" }, "later"], nil, ["429 Slow", { "Retry-After" => "7" }, ""],
               ["504 Late", {}, ""], DONE]
    with(*answers) do |srv|
      ol, waits = client(srv.host)
      ol.forget("u1", "withdraw")
      assert_equal 5, srv.calls.size
      assert_equal 1, srv.calls.map { |c| c[1] }.uniq.size, "the same call"
      assert_equal 60, waits[0]
      assert waits[1] >= 1 && waits[2] >= 7 && waits[3] >= 1, waits.inspect
    end
  end

  def test_it_never_says_that_it_is_done_when_it_is_not
    moved = "https://new.example.com/ol/api/projects/shop/people/u%2F42/forget?reason=leave"
    [[["400 No", {}, "no"], "HTTP 400"],
     [["401 No", {}, "no"], "HTTP 401"],
     [["403 No", {}, "no"], "HTTP 403"],
     [["404 No", {}, "no"], "HTTP 404"],
     [["204 Empty", {}, ""], "HTTP 204"],
     [["200 OK", {}, "<html>Sign in</html>"], "not as OpenLens does"],
     [["200 OK", {}, '{"done":false}'], "not as OpenLens does"],
     [["200 OK", {}, "null"], "not as OpenLens does"],
     [["301 Moved", { "Location" => moved }, ""], "a redirect to https://new.example.com/ol: "],
     [["302 Found", { "Location" => "https://sso.example.com/login/u%2F42" }, ""], "a redirect to https://sso.example.com: "],
     [["307 Moved", { "Location" => "/login/u%2F42" }, ""], "a redirect to http://127.0.0.1:"]].each do |answer, text|
      with(answer, DONE) do |srv|
        e = refusal { client(srv.host)[0].forget("u/42") }
        assert_equal [answer[0].to_i, false], [e.status, e.retryable?]
        assert_includes e.message, text
        refute_match(%r{u(/|%2F)42}, e.message)
        assert_equal 1, srv.calls.size, "asked once, and no redirect followed"
      end
    end
  end

  def test_it_gives_up_in_the_end_and_says_that_it_may_be_sent_again
    [["503 Later", { "Retry-After" => "60" }, ""], ["500 Oops", {}, ""], nil].each do |answer|
      with(answer) do |srv|
        ol, waits = client(srv.host)
        e = refusal { ol.forget("u1") }
        assert_equal [answer ? answer[0].to_i : 0, true], [e.status, e.retryable?]
        assert_operator srv.calls.size, :>, 1
        assert_operator waits.sum, :<=, 300
      end
    end
    # No use to wait for longer than that.
    with(["503 Later", { "Retry-After" => "3600" }, ""]) do |srv|
      ol, waits = client(srv.host)
      assert_equal 503, refusal { ol.forget("u1") }.status
      assert_empty waits
    end
  end

  def test_it_asks_nothing_without_a_person_a_reason_it_knows_or_its_token
    with(DONE) do |srv|
      [[""], ["  "], [nil], ["u1", "bye"], ["u1", ""], ["u1", nil]].each do |args|
        e = refusal { client(srv.host)[0].forget(*args) }
        assert_equal [0, false], [e.status, e.retryable?]
      end
      [nil, "", " \n", "olt_a\nolt_b", "olt_é"].each do |token|
        e = refusal { client(srv.host, erase_token: token, token: "olt_w")[0].forget("u1") }
        assert_includes e.message, "erase_token"
        refute_includes e.message, "olt_"
      end
      assert_empty srv.calls
    end
  end

  def test_the_token_and_the_person_are_in_no_error_nor_in_the_text_of_the_client
    ol, = client("http://127.0.0.1:9")
    ol.define_singleton_method(:http) { |uri, *| raise IOError, "Bearer #{TOKEN} #{uri}" }
    e = refusal { ol.forget("u42") }
    assert_includes e.message, "IOError"
    [e.full_message, e.inspect, e.cause.inspect, ol.inspect, ol.to_s].each do |text|
      refute_includes text, TOKEN
      refute_includes text, "u42"
    end
  end
end
