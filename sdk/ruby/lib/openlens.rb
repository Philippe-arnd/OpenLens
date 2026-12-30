# frozen_string_literal: true

# OpenLens server SDK for Ruby: a thin client over the HTTP API.
#
# Standard library only. Events are queued and sent in batches from a
# background thread, started by the first event of each process, and what is
# left goes when the process ends (not after exit! or a kill); errors never
# raise into the app (they go to on_error), except those of forget.
#
#   ol = OpenLens::Client.new(host: "https://lens.example.com", key: "pk_...", release: "v1.4.2")
#   ol.identify("42", role: "owner", account: "acme")
#   ol.capture("42", "invoice_sent")
#   ol.enabled?("new-billing", "42", role: "owner")
#   ol.shutdown
#
# Server errors: ol.capture_exception(e) in a rescue, or ol.capture_uncaught
# once at start-up for crashes.
#
# In a signal handler (trap), shutdown works and a capture does not: Ruby lets
# it take no lock.
require "date"
require "json"
require "net/http"
require "rbconfig"
require "securerandom"
require "time"
require "uri"

module OpenLens
  VERSION = "0.1.0"
  # The distinct id of events that belong to no user (server errors).
  SERVER_ID = "$server"
  # The header the browser SDK adds to its own requests: the session id.
  SESSION_HEADER = "x-openlens-session"
  # What it says when the browser SDK measures the person anonymously (D-331).
  ANONYMOUS = "$anonymous"
  # Variables hosts set to the deployed commit, in order of preference (#495).
  COMMIT_VARS = %w[SOURCE_COMMIT GITHUB_SHA VERCEL_GIT_COMMIT_SHA CF_PAGES_COMMIT_SHA
                   RENDER_GIT_COMMIT HEROKU_SLUG_COMMIT].freeze
  # At most this many errors with one message per minute.
  MAX_SAME_ERROR = 5
  # Events kept while the server is away: past it, the oldest go.
  MAX_AWAY = 5000
  # Events and bytes that may wait at all, in a burst: a bound on memory.
  MAX_QUEUE = 50_000
  MAX_QUEUE_BYTES = 32_000_000
  # Most events and bytes in one request: the server takes 1,000 and 1 MiB.
  MAX_BATCH = 500
  MAX_BODY = 900_000
  # How long forget sends the same call again, and how long it waits for one
  # answer (seconds): OpenLens answers within 2 minutes.
  FORGET_FOR = 300
  FORGET_ANSWER = 130
  # Deepest value the server stores: 1 for a text or a number, and 1 more for
  # each list or hash around it.
  MAX_DEPTH = 10
  # Most bytes the server stores of one event's properties.
  MAX_PROPERTIES = 64 * 1024
  # Properties it stores apart: they do not count in that size.
  APART = %w[$current_url $pathname $feature $role $account $plan $environment $release $flags].freeze
  # Events whose long texts it cuts itself.
  CUT = %w[$feedback $mood $mood_shown $ai_outcome $search invite_sent invite_accepted].freeze
  TRACEPARENT = /\A([0-9a-f]{2})-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}\z/.freeze
  TRACE_ID = /\A[0-9a-f]{32}\z/.freeze
  SESSION_ID = /\A[A-Za-z0-9_-]{1,100}\z/.freeze
  LIB_DIRS = [RbConfig::CONFIG["rubylibdir"], RbConfig::CONFIG["rubyarchdir"]].compact.freeze

  # The release the host exposes: the deployed commit (shortened to 12
  # characters when it is a full hash), else nil.
  def self.detect_release(env)
    COMMIT_VARS.each do |name|
      v = env[name].to_s.strip
      next if v.empty?

      return v.match?(/\A\h{13,64}\z/) ? v[0, 12].downcase : v[0, 200]
    end
    nil
  end

  # trace_id of the incoming W3C traceparent (read, never written) and
  # session_id from the browser SDK's x-openlens-session header, or
  # anonymous when that header says so, for
  # capture_exception. Takes plain headers or a Rack env (HTTP_TRACEPARENT).
  def self.request_context(headers)
    h = {}
    headers.each { |k, v| h[k.to_s.downcase.sub(/\Ahttp_/, "").tr("_", "-")] = v.to_s.strip }
    ctx = {}
    m = TRACEPARENT.match(h["traceparent"].to_s)
    if m && m[1] != "ff" && m[2] =~ /[^0]/ && m[3] =~ /[^0]/
      ctx[:trace_id] = m[2]
    end
    sid = h[SESSION_HEADER].to_s
    ctx[:session_id] = sid if sid.match?(SESSION_ID)
    ctx[:anonymous] = true if sid == ANONYMOUS
    ctx
  end

  # The first backtrace line outside gems and Ruby's own library, as
  # "file:line:0": the error's group is its message @ this file.
  def self.app_frame(backtrace)
    Array(backtrace).first(50).each do |line|
      m = /\A(.+?):(\d+)(?::in |\z)/.match(line.to_s)
      next unless m

      file = m[1]
      next if file.start_with?("<") || file.include?("/gems/") || LIB_DIRS.any? { |d| file.start_with?(d) }

      return "#{file}:#{m[2]}:0"
    end
    nil
  end

  # A date and time as RFC 3339, the only form the server reads.
  def self.moment(value)
    return "#{value.iso8601}T00:00:00Z" if value.is_a?(Date) && !value.is_a?(DateTime)

    value.respond_to?(:iso8601) ? value.iso8601 : value.to_s
  end

  # The value as JSON can hold it, `inside` so many lists and hashes: a date in
  # RFC 3339, another type as its own to_json gives it (its text by default).
  # Raises for what has no such form or is too deep, as is a list that contains
  # itself.
  def self.plain(value, inside = 0)
    raise ArgumentError, "too deep" if inside == MAX_DEPTH

    case value
    when nil, true, false then value
    when Integer
      raise ArgumentError, "too large" if value.bit_length > 1023

      value
    when Float
      raise ArgumentError, "not a finite number" unless value.finite?

      value
    when String, Symbol then text(value.to_s)
    when Array then value.map { |v| plain(v, inside + 1) }
    when Hash then value.to_h { |k, v| [text(k.to_s), plain(v, inside + 1)] }
    else
      value.respond_to?(:iso8601) ? value.iso8601 : plain(JSON.parse(JSON.generate(value)), inside)
    end
  end

  # The text in UTF-8, what cannot be read in it replaced: one bad character
  # would make JSON, or the server, refuse every event sent with it.
  def self.text(value)
    return value.dup.force_encoding(Encoding::UTF_8).scrub if value.encoding == Encoding::BINARY

    value.encode(Encoding::UTF_8, invalid: :replace, undef: :replace).scrub
  end

  # Would the server store an event of this size?
  def self.fits?(event, line, props)
    return true if line.bytesize <= MAX_PROPERTIES || CUT.include?(event)

    counted = props.reject { |k, v| APART.include?(k) && !v.nil? && !v.is_a?(Array) && !v.is_a?(Hash) }
    JSON.generate(counted, max_nesting: 0).bytesize <= MAX_PROPERTIES
  end

  # One segment of a path, with every reserved character encoded.
  def self.segment(value)
    URI.encode_www_form_component(text(value)).gsub("+", "%20").gsub("*", "%2A")
  end

  # What forget raises: OpenLens did not say that the person is erased. status
  # is its answer, 0 without one; retryable: the same call may work later. Its
  # text has neither the person's id nor the token.
  class ForgetError < StandardError
    attr_reader :status, :retryable
    alias retryable? retryable

    def initialize(message = nil, status: 0, retryable: false)
      super(message)
      @status = status
      @retryable = retryable
    end
  end

  class Client
    # A script that ends without shutdown: the threads end with it. Runs after
    # what the app does at its own exit, since it was registered before.
    ALL = ObjectSpace::WeakMap.new
    # What a token is made of: anything else in a header is an error.
    TOKEN = /\A[!-~]+\z/
    private_constant :ALL, :TOKEN
    at_exit { ALL.keys.each { |client| client.send(:shutdown_at_exit) } }

    def initialize(host:, key:, release: nil, environment: nil, flush_at: 50,
                   flush_interval: 5.0, timeout: 5.0, on_error: nil, token: nil, project: "default",
                   erase_token: nil)
      raise ArgumentError, "OpenLens: host and key are required" if host.to_s.empty? || key.to_s.empty?

      @host = host.to_s.chomp("/")
      @key = key
      # An API token with the `write` scope on this project, for
      # subscription only (#1102): a secret, unlike the key.
      @token = token.to_s.strip
      # Another one, with the `erase` scope, for forget only.
      @erase_token = erase_token.to_s.strip
      @project = project
      # An explicit release wins; else what the host exposes (#495).
      @release = release || OpenLens.detect_release(ENV)
      @environment = environment || ENV.fetch("OPENLENS_ENVIRONMENT", "production")
      @flush_at = flush_at
      @flush_interval = flush_interval
      @timeout = timeout
      @on_error = on_error
      @seen_minute = -1
      @seen_errors = {}
      @lock = Mutex.new
      reset
      ALL[self] = true
    end

    # Without the tokens, nor what waits in the queue.
    def inspect
      "#<#{self.class.name} #{@host}>"
    end

    # Record an event for a user.
    def capture(distinct_id, event, properties = {})
      push(distinct_id, event, properties, nil)
    end

    # Report a server exception. It is sent as $error with $kind "server", so
    # it is grouped and compared per release like a browser error.
    # session_id:, trace_id: and anonymous: (distinct_id: is then not sent)
    # come from OpenLens.request_context(headers); route: is the route
    # template ("/entries/:id"), never the raw URL. Never raises.
    def capture_exception(err, distinct_id: nil, session_id: nil, trace_id: nil, route: nil, method: nil,
                          properties: {}, anonymous: false)
      return if err.nil? || reported?(err)

      name = err.is_a?(Exception) ? err.class.name.to_s : "Error"
      message = "#{name}: #{err.is_a?(Exception) ? err.message : err}"[0, 500]
      return unless allow_error?(message)

      props = (properties || {}).transform_keys(&:to_s).merge("$kind" => "server", "$message" => message)
      trace = err.is_a?(Exception) ? err.backtrace : nil
      if trace
        props["$stack"] = ([message] + trace.first(50)).join("\n")[0, 4000]
        source = OpenLens.app_frame(trace)
        props["$source"] = source if source
      end
      # OpenTelemetry semantic-convention names next to OpenLens's own.
      props["exception.type"] = name[0, 200]
      props["http.route"] = route.to_s[0, 300] if route
      props["http.request.method"] = method.to_s.upcase[0, 10] if method
      props["trace_id"] = trace_id if trace_id.is_a?(String) && trace_id.match?(TRACE_ID) && trace_id =~ /[^0]/
      sid = session_id if session_id.is_a?(String) && session_id.match?(SESSION_ID)
      push((distinct_id unless anonymous) || SERVER_ID, "$error", props, sid)
    rescue StandardError => e
      report(e)
    end

    # Report the exception that ends the process (not exit or Ctrl-C), send
    # it at once, then let Ruby fail as it would have. Opt-in.
    def capture_uncaught
      at_exit do
        e = $!
        unless e.nil? || e.is_a?(SystemExit) || e.is_a?(Interrupt)
          capture_exception(e)
          flush
        end
      end
    end

    private def push(distinct_id, event, properties, session_id)
      return if distinct_id.to_s.empty? || event.to_s.empty?

      props = { "$lib" => "ruby", "$environment" => OpenLens.text(@environment.to_s) }
      props["$release"] = OpenLens.text(@release.to_s) if @release
      # Copied now: the app may change its lists before they are sent.
      (properties || {}).each do |k, v|
        props[OpenLens.text(k.to_s)] = OpenLens.plain(v)
      rescue StandardError, SystemStackError # a to_json that calls itself
        report(ArgumentError.new("OpenLens: property \"#{k}\" of \"#{event}\" left out: " \
                                 "it cannot be written as JSON, or nests too deep"))
      end
      item = {
        "event" => OpenLens.text(event.to_s),
        "distinct_id" => OpenLens.text(distinct_id.to_s),
        "uuid" => SecureRandom.uuid,
        "timestamp" => now,
        "properties" => props
      }
      item["session_id"] = session_id if session_id
      line = JSON.generate(item, max_nesting: 0) # bounded by OpenLens.plain
      unless OpenLens.fits?(event.to_s, line, props)
        return report(ArgumentError.new("OpenLens: event \"#{event}\" dropped: its properties pass 64 KB"))
      end

      failed = @lock.synchronize do
        after_fork
        @queue << line
        @bytes += line.bytesize
        bound
        error = @thread&.alive? ? nil : start
        # Not for an error handler that captures: it would go on for ever.
        if @queue.size >= @flush_at && !@failing && !@send_lock.owned?
          @woken = true
          @signal.broadcast
        end
        error
      end
      report(failed) if failed
    rescue StandardError => e
      report(e)
    end

    # Mark a use of a feature (a task start).
    def feature(distinct_id, key, properties = {})
      capture(distinct_id, "$feature", (properties || {}).merge("$feature" => key))
    end

    # What became of one answer of an AI feature: shown, accepted, edited,
    # rejected, retried or abandoned. Never the prompt nor the answer. id: is
    # your own id of the answer (its outcomes count once); session_id: comes
    # from OpenLens.request_context(headers).
    def ai_outcome(distinct_id, feature, outcome, prompt_version: nil, model: nil, id: nil, session_id: nil)
      labels = { "$about" => feature, "$outcome" => outcome, "$prompt_version" => prompt_version,
                 "$model" => model, "$interaction" => id }.compact
      push(distinct_id, "$ai_outcome", labels, session_id.to_s.match?(SESSION_ID) ? session_id.to_s : nil)
    end

    # Set the user's role (and account, plan): what OpenLens slices every KPI by.
    # created_at (a Time or an RFC 3339 string) is when the account was
    # created: its signup, so a user who signed up before the wiring is not new.
    # seats: is how many the account pays. display_name: is the name that the
    # pages show instead of the id: never an email address.
    def identify(distinct_id, role: nil, account: nil, plan: nil, created_at: nil, seats: nil, display_name: nil)
      p = { "$role" => role, "$account" => account, "$plan" => plan }.compact
      p["$created_at"] = OpenLens.moment(created_at) if created_at
      p["$seats"] = seats.to_i if seats
      p["$display_name"] = display_name.to_s if display_name
      capture(distinct_id, "$identify", p)
    end

    # Is a flag on for this user? false on any error.
    # plan: and properties: feed the flag's rules (never stored).
    def enabled?(flag, distinct_id, role: nil, account: nil, plan: nil, properties: {})
      q = { "key" => @key, "distinct_id" => distinct_id.to_s, "role" => role, "account" => account, "plan" => plan }.compact
      properties.first(20).each do |k, v|
        q["p.#{k.to_s.downcase}"] = v.to_s unless v.nil? || v.to_s.empty?
      end
      # Apart from the query: the error of a wrong host quotes its URI.
      uri = URI("#{@host}/flags")
      res = http(uri) { |h| h.get("#{uri.path}?#{URI.encode_www_form(q)}") }
      raise "OpenLens: flags returned #{res.code}" unless res.code.to_i < 300

      flags = JSON.parse(res.body)["flags"]
      flags.is_a?(Array) && flags.include?(flag)
    rescue StandardError => e
      report(e)
      false
    end

    # Job check-in (#609): call it at the end of a cron or background job,
    # so OpenLens alerts when the job does not run, fails or gets slower.
    # status: "ok" (default) or "error"; ms: the run's duration;
    # expect_every: seconds between runs, instead of the learned schedule.
    # Sent at once; false on any error, never raises.
    def check_in(slug, status: nil, ms: nil, expect_every: nil)
      q = { "status" => status, "ms" => ms&.round&.clamp(0, nil), "expectEvery" => expect_every&.round }.compact
      path = "/check-in/#{URI.encode_www_form_component(slug.to_s)}"
      path += "?#{URI.encode_www_form(q)}" unless q.empty?
      uri = URI("#{@host}#{path}")
      res = http(uri) { |h| h.post(uri.request_uri, "", "content-type" => "text/plain", "x-openlens-key" => @key) }
      return true if res.code.to_i < 300

      report(RuntimeError.new("OpenLens: check-in returned #{res.code}"))
      false
    rescue StandardError => e
      report(e)
      false
    end

    # What a subscription became (#1102): call it from your billing webhooks.
    # Sent at once with the client's token:, never with the public key.
    # amount: is what one interval: ("month", "quarter" or "year") costs,
    # seats included, in units of the currency (49.9, not 4990); status: is
    # "trialing", "active", "past_due", "paused" or "canceled". No card and no
    # billing address. False on any error, never raises.
    def subscription(account:, amount:, currency:, status:, subscription: nil, plan: nil, interval: nil,
                     seats: nil, at: nil)
      # Checked here: Net::HTTP says a token it cannot send in its error.
      unless @token.match?(TOKEN)
        raise ArgumentError, "OpenLens: subscription needs the client's token:, an API token with the `write` scope"
      end

      body = { "account" => account, "subscription" => subscription, "plan" => plan, "amount" => amount,
               "currency" => currency, "interval" => interval, "status" => status, "seats" => seats,
               "at" => at && OpenLens.moment(at), "environment" => @environment }.compact
      uri = URI("#{@host}/api/projects/#{URI.encode_www_form_component(@project.to_s)}/subscriptions")
      res = http(uri) do |h|
        h.post(uri.request_uri, JSON.generate(body),
               "content-type" => "application/json", "authorization" => "Bearer #{@token}")
      end
      return true if res.code.to_i < 300

      report(RuntimeError.new("OpenLens: subscription returned #{res.code}"))
      false
    rescue StandardError => e
      report(e)
      false
    end

    # Erase a person: what they did, their profile, their recordings, and the
    # rest of the list in docs/privacy.md (D-300, D-301). What your team wrote
    # about them, such as a ticket, stays.
    # "leave": they close their account, and nothing about this id is ever kept
    # again. "withdraw": they take back the detailed measurement, and may accept
    # again later; change the mode in the browser first.
    #
    # The one call that raises: it returns true only once OpenLens says that it
    # is done, and raises a ForgetError otherwise. It sends the same call again
    # for up to 5 minutes, so call it from a job that can run again, not from a
    # request.
    def forget(who, reason = "leave")
      who = OpenLens.text(who.to_s).gsub(/\A[[:space:]]+|[[:space:]]+\z/, "") # as the id of an event is
      raise ForgetError, "OpenLens: forget needs the id of a person" if who.empty?
      unless %w[leave withdraw].include?(reason.to_s)
        raise ForgetError, 'OpenLens: forget takes the reason "leave" or "withdraw"'
      end
      unless @erase_token.match?(TOKEN)
        raise ForgetError, "OpenLens: forget needs the client's erase_token:, an API token with the `erase` scope"
      end

      path = "/api/projects/#{OpenLens.segment(@project.to_s)}/people/#{OpenLens.segment(who)}/forget"
      stop = clock + FORGET_FOR
      pause = 1
      loop do
        error, after = try_forget(path, reason, (stop - clock).clamp(1, FORGET_ANSWER))
        return true unless error

        wait = [pause, after].max
        raise error if !error.retryable || clock + wait >= stop

        nap(wait)
        pause = [2 * pause, 60].min
      end
    end

    # Send queued events now, once the request being sent has ended.
    def flush
      deliver
    end

    # Send what is left and stop the background thread. It gives up after about
    # two timeouts, and reports the events it could not send. Called when the
    # process ends, if the app did not.
    def shutdown
      return if @closing.equal?(Thread.current) # on_error called it, to say what this one could not send
      return finish unless in_trap?

      # The code that the signal interrupted may hold a lock, and it goes on
      # after the handler only: nothing to wait for then.
      held = @lock.owned? || @send_lock.owned?
      Thread.new { finish }.join(held ? 0 : 2 * @timeout)
    rescue StandardError => e # no thread left
      report(e)
    end

    private

    def shutdown_at_exit
      # Events came since the last shutdown, or a signal handler started one.
      shutdown if @thread || @closing
    end

    # Ruby lets a signal handler take no lock.
    def in_trap?
      Mutex.new.synchronize { false }
    rescue ThreadError
      true
    end

    def finish
      thread = @lock.synchronize do
        after_fork
        @closing = Thread.current
        @deadline = clock + @timeout
        running = @thread
        @thread = nil
        @signal.broadcast
        running
      end
      thread.join(@timeout) if thread&.alive? && !thread.equal?(Thread.current)
      deliver
      left = @queue.size
      # A server that is away was reported by this last try.
      return unless left.positive? && (!@failing || @misled)

      report(RuntimeError.new("OpenLens: #{left} events not sent before the shutdown"))
    rescue StandardError => e
      report(e)
    ensure
      @deadline = Float::INFINITY
      @closing = nil
    end

    # An empty queue and no thread: a new client, or a forked process.
    def reset
      @pid = Process.pid
      @queue = [] # each event as JSON
      @bytes = 0
      @dropped = 0 # by the full queue, since the last report
      # The background thread, as long as it is this one; nil, or one that
      # ended: the next event starts one.
      @thread = nil
      @signal = ConditionVariable.new
      @woken = false
      # The last request failed and its events are queued again: the thread
      # tries again at its interval, a full queue does not wake it.
      @failing = false
      # What on_error was told of an answer that is not OpenLens's: a mistake
      # of the settings is said once, until OpenLens answers.
      @misled = nil
      @send_lock = Mutex.new # one request at a time
      @deadline = Float::INFINITY # when shutdown stops starting requests
      @closing = nil # the thread that is in shutdown
    end

    # A forked worker (Puma with preload_app!) has none of its parent's
    # threads, and its parent sends the events it had queued. Under @lock.
    def after_fork
      reset if @pid != Process.pid
    end

    # Keep the latest events. Under @lock.
    def bound
      most = @failing ? MAX_AWAY : MAX_QUEUE
      while @queue.size > most || @bytes > MAX_QUEUE_BYTES
        @bytes -= @queue.shift.bytesize
        @dropped += 1
      end
    end

    # Start the background thread; the error when it cannot. Under @lock.
    def start
      @thread = Thread.new { run }
      nil
    rescue StandardError => e
      @thread = nil
      e
    end

    def run
      loop do
        mine = @lock.synchronize do
          @signal.wait(@lock, @flush_interval) if !@woken && @thread.equal?(Thread.current)
          @woken = false
          @thread.equal?(Thread.current)
        end
        break unless mine

        deliver
      end
    end

    # Send the events queued now, in as many requests as they need. When the
    # server is away (no answer, 429, 5xx, or something else answers in its
    # place) they are queued again, with the same uuids, so none counts twice;
    # what it refuses is dropped.
    def deliver
      @lock.synchronize { after_fork }
      return if @send_lock.owned? # on_error called flush: it would fail and report again

      @send_lock.synchronize do
        left = @queue.size
        while left.positive? && clock < @deadline
          lines = take([left, MAX_BATCH].min)
          break if lines.empty?

          left -= lines.size
          post(lines)
          if @failing
            put_back(lines)
            break
          end
        end
        dropped = @lock.synchronize do
          count = @dropped
          @dropped = 0
          count
        end
        report(RuntimeError.new("OpenLens: #{dropped} events dropped, the oldest of a full queue")) if dropped.positive?
      end
    rescue StandardError => e
      report(e)
    end

    # Take the events of one request from the queue.
    def take(most)
      @lock.synchronize do
        n = size = 0
        while n < most && n < @queue.size
          more = @queue[n].bytesize
          break if n.positive? && size + more + n > MAX_BODY

          size += more
          n += 1
        end
        @bytes -= size
        @queue.shift(n)
      end
    end

    def put_back(lines)
      @lock.synchronize do
        @queue.unshift(*lines)
        @bytes += lines.sum(&:bytesize)
        bound
      end
    end

    # Send one batch. @failing: the server is away and may take it later; known
    # before the report, since the app goes on capturing.
    def post(lines)
      uri = URI("#{@host}/capture")
      body = "{\"sent_at\":\"#{now}\",\"batch\":[#{lines.join(",")}]}"
      res = http(uri) do |h|
        h.post(uri.request_uri, body, "content-type" => "application/json", "x-openlens-key" => @key)
      end
      code = res.code.to_i
      refused = refused_by(res.body) if code < 300
      other = if code.between?(300, 399)
                "a redirect#{leads_to(res["location"], uri, "/capture")}: host: must be the final address of OpenLens"
              elsif code < 300 && refused.nil?
                "but not as OpenLens does: check host: and the proxy in front of it"
              end
      @failing = !other.nil? || code == 429 || code >= 500
      return misled("answered HTTP #{code}, #{other}") if other

      @misled = nil unless @failing
      return report(RuntimeError.new("OpenLens: capture returned #{code}")) if code >= 300

      report(RuntimeError.new("OpenLens: #{refused} events refused by the server")) if refused.positive?
    rescue StandardError => e
      @failing = true
      report(e)
    end

    # One call of forget: why it is not done, and how many seconds the server
    # asks to wait. What Net::HTTP raises is never shown, nor kept as the
    # cause: it may hold the address or the token.
    def try_forget(path, reason, timeout)
      uri = URI("#{@host}#{path}?reason=#{reason}")
      res = http(uri, timeout) do |h|
        h.max_retries = 0 # it would wait for the answer once more
        h.delete(uri.request_uri, "authorization" => "Bearer #{@erase_token}")
      end
      code = res.code.to_i
      if code.between?(300, 399)
        to = leads_to(res["location"], uri, path)
        return ForgetError.new("OpenLens: forget answered HTTP #{code}, a redirect#{to}: " \
                               "host: must be the final address of OpenLens", status: code), 0
      end
      if code != 200
        after = res["retry-after"].to_s[/\A\d{1,6}\z/].to_i
        return ForgetError.new("OpenLens: forget answered HTTP #{code}", status: code,
                                                                         retryable: code == 429 || code >= 500), after
      end
      return nil, 0 if done?(res.body)

      [ForgetError.new("OpenLens: forget answered HTTP 200, but not as OpenLens does: " \
                       "check host: and the proxy in front of it", status: 200), 0]
    rescue StandardError => e
      [ForgetError.new("OpenLens: forget got no answer: #{e.class.name}", retryable: true), 0]
    end

    # Does this answer to forget say that the person is erased?
    def done?(answer)
      JSON.parse(answer)["done"] == true
    rescue StandardError
      false
    end

    def misled(how)
      return if @misled == how

      @misled = how
      report(RuntimeError.new("OpenLens: /capture #{how}"), loud: true)
    end

    # How many events the server took but could not store: a name or an id too
    # long. nil when the answer is not the one of /capture: a page that
    # something in front of it gave.
    def refused_by(answer)
      said = JSON.parse(answer)
      said["rejected"].to_a.size if said["accepted"].is_a?(Integer)
    rescue StandardError
      nil
    end

    # " to <address>" for a redirect of uri: the one to give as host: when it
    # leads to the same path, else the site alone. Never its query, nor another
    # path: they may name someone.
    def leads_to(location, uri, path)
      to = URI.join(uri.to_s, location)
      return "" unless to.is_a?(URI::HTTP) && to.host

      port = to.port == to.default_port ? "" : ":#{to.port}"
      base = to.path.end_with?(path) ? to.path.delete_suffix(path) : ""
      " to #{to.scheme}://#{to.host}#{port}#{base}"
    rescue StandardError # none, or not an address
      ""
    end

    # Without a handler an error is silent, unless it is loud: no event
    # arrives until the settings change, and nobody would know (D-319).
    def report(error, loud: false)
      if @on_error
        @on_error.call(error)
      elsif loud
        warn(error.message)
      end
    rescue StandardError
      nil # the app's own handler failed
    end

    def clock
      Process.clock_gettime(Process::CLOCK_MONOTONIC)
    end

    def nap(seconds)
      sleep(seconds)
    end

    # The same exception object is reported once.
    def reported?(err)
      return true if err.instance_variable_defined?(:@__openlens_reported)

      err.instance_variable_set(:@__openlens_reported, true)
      false
    rescue StandardError # a frozen exception
      false
    end

    # At most MAX_SAME_ERROR of one message per minute.
    def allow_error?(message)
      minute = Time.now.to_i / 60
      n = @lock.synchronize do
        if minute != @seen_minute
          @seen_minute = minute
          @seen_errors.clear
        end
        c = @seen_errors.fetch(message, 0) + 1
        @seen_errors[message] = c if @seen_errors.size < 1000 || @seen_errors.key?(message)
        c
      end
      n <= MAX_SAME_ERROR
    end

    def now
      Time.now.utc.iso8601(3)
    end

    def http(uri, timeout = @timeout, &block)
      Net::HTTP.start(uri.host, uri.port, use_ssl: uri.scheme == "https",
                                          open_timeout: timeout, read_timeout: timeout,
                                          write_timeout: timeout, &block)
    end
  end
end
