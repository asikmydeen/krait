// A small C++ shim exposing Node.js embedding through a C API.
//
// It uses the official C++ embedder API documented at
// https://nodejs.org/api/embedding.html .
// Build with:
//
//   c++ -std=c++20 -I/opt/homebrew/opt/node/include/node -fPIC -c node_shim.cc -o node_shim.o
//   ar rcs libkraitnode.a node_shim.o
//
// and link a Krait program with:
//
//   krait build app.kr -o app \
//       --cc-flags "-Lexamples/nodelib -lkraitnode /opt/homebrew/opt/node/lib/libnode.147.dylib -lc++ -L/opt/homebrew/lib"

#include <node.h>
#include <v8.h>

#include <cstdio>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#ifdef KRAIT_NPM_ANCHOR
#include <fcntl.h>
#include <uv.h>
#define KRAIT_NPM_EVENT_LOOP
#else
#define KRAIT_NPM_ANCHOR ""
#endif

namespace {

std::shared_ptr<node::InitializationResult> g_init;
std::unique_ptr<node::MultiIsolatePlatform> g_platform;
std::unique_ptr<node::CommonEnvironmentSetup> g_setup;
std::mutex g_start_mutex;
bool g_started = false;
bool g_initialized = false;
thread_local std::string t_last;

// Defines globalThis.__krait_run__(src): runs `src` in this context while
// capturing what it writes to stdout, and returns the captured text.
const char* kPrelude =
#ifdef KRAIT_NPM_EVENT_LOOP
    "void process.stdout; void process.stderr;\n"
#endif
R"JS(
const __krait_vm = require('vm');
const __krait_createRequire = require('module').createRequire;
async function __krait_invoke(anchor, specifier, member, json) {
  if (!anchor) throw new Error('build this program with a Krait npm installation');
  const args = JSON.parse(json);
  if (!Array.isArray(args)) throw new TypeError('expected a JSON array of arguments');
  const load = __krait_createRequire(anchor);
  let mod;
  try {
    mod = load(specifier);
  } catch (err) {
    if (!['ERR_REQUIRE_ESM', 'ERR_REQUIRE_ASYNC_MODULE', 'ERR_PACKAGE_PATH_NOT_EXPORTED'].includes(err?.code)) throw err;
    mod = await load('./.krait/import.cjs')(specifier);
  }
  let receiver = undefined;
  let fn = mod;
  if (member) {
    for (const key of member.split('.')) {
      receiver = fn;
      fn = receiver[key];
    }
  } else if (typeof fn !== 'function') {
    fn = mod.default;
  }
  if (typeof fn !== 'function') throw new TypeError(specifier + ' export ' + JSON.stringify(member) + ' is not callable');
  const value = await Reflect.apply(fn, receiver, args);
  return JSON.stringify(value, (key, part) => {
    if (part === undefined || typeof part === 'function' || typeof part === 'symbol' ||
        typeof part === 'number' && !Number.isFinite(part)) {
      throw new TypeError('npm export did not return a JSON value');
    }
    if (part !== null && typeof part === 'object' && !Array.isArray(part) &&
        Object.prototype.toString.call(part) !== '[object Object]') {
      throw new TypeError('npm export did not return a JSON object');
    }
    return part;
  });
}
globalThis.__krait_call__ = function(...args) {
  const pending = __krait_invoke(...args).finally(async () => {
    // A pipe may still have queued writes after the export returns or throws.
    for (const stream of [process.stdout, process.stderr]) {
      if (stream.writableLength > 0) {
        await new Promise((resolve, reject) => stream.write('', err => err ? reject(err) : resolve()));
      }
    }
  });
  pending.catch(() => {});  // The C++ caller retrieves the rejection.
  return pending;
};
globalThis.__krait_run__ = function(src) {
  let out = '';
  const origWrite = process.stdout.write;
  process.stdout.write = function(chunk, enc, cb) {
    out += (typeof chunk === 'string') ? chunk : String(chunk);
    if (typeof enc === 'function') enc();
    else if (typeof cb === 'function') cb();
    return true;
  };
  try {
    const r = __krait_vm.runInThisContext(src, { filename: 'krait' });
    if (r !== undefined) out += String(r);
  } catch (err) {
    out += 'Error: ' + (err && err.stack ? err.stack : String(err));
  } finally {
    process.stdout.write = origWrite;
  }
  return out;
};
)JS";

int start() {
  if (g_started) return 0;
  // V8 can be initialized only once in the life of this process.
  if (g_initialized) return 1;
  g_initialized = true;
#ifdef KRAIT_NPM_EVENT_LOOP
  // Opening Node's stdio streams can turn a shared pipe nonblocking. C stdio
  // would then drop output on EAGAIN when the pipe is full.
  struct Stdio { int flags[3]; bool ok; };
  Stdio stdio = {{-1, fcntl(1, F_GETFL), fcntl(2, F_GETFL)}, true};
#endif
  std::vector<std::string> args = {"krait"};
  g_init = node::InitializeOncePerProcess(args, {
      node::ProcessInitializationFlags::kNoInitializeV8,
      node::ProcessInitializationFlags::kNoInitializeNodeV8Platform,
  });
  if (g_init->early_return() != 0) return 1;
  g_platform = node::MultiIsolatePlatform::Create(4);
  v8::V8::InitializePlatform(g_platform.get());
  if (!v8::V8::Initialize()) return 4;
  std::vector<std::string> errors;
  g_setup = node::CommonEnvironmentSetup::Create(g_platform.get(), &errors, args, g_init->exec_args());
  if (!g_setup) {
    v8::V8::Dispose();
    v8::V8::DisposePlatform();
    return 2;
  }
  v8::Isolate* isolate = g_setup->isolate();
  node::Environment* env = g_setup->env();
  {
    v8::Locker locker(isolate);
    v8::Isolate::Scope isolate_scope(isolate);
    v8::HandleScope handle_scope(isolate);
    v8::Context::Scope context_scope(g_setup->context());
    v8::MaybeLocal<v8::Value> r = node::LoadEnvironment(env, kPrelude);
    if (r.IsEmpty()) {
      return 3;
    }
#ifdef KRAIT_NPM_EVENT_LOOP
    uv_walk(g_setup->event_loop(), [](uv_handle_t* h, void* data) {
      if (h->type != UV_NAMED_PIPE && h->type != UV_TTY && h->type != UV_TCP) return;
      uv_os_fd_t fd;
      if (uv_fileno(h, &fd) || (fd != 1 && fd != 2)) return;
      auto* stdio = static_cast<Stdio*>(data);
      if (stdio->flags[fd] >= 0 && !(stdio->flags[fd] & O_NONBLOCK) &&
          uv_stream_set_blocking(reinterpret_cast<uv_stream_t*>(h), 1)) stdio->ok = false;
    }, &stdio);
    if (!stdio.ok) return 5;
#endif
  }
  g_started = true;
  return 0;
}

// The caller holds g_start_mutex from startup through this call. Keep the
// isolate alive across lookup, invocation and copying the returned string.
bool invoke(const char* name, int count, const char* const* strings) {
  if (start() != 0) {
    t_last = "Error: node failed to start";
    return false;
  }
  v8::Isolate* isolate = g_setup->isolate();
  v8::Locker locker(isolate);
  v8::Isolate::Scope isolate_scope(isolate);
  v8::HandleScope handle_scope(isolate);
  v8::Local<v8::Context> context = g_setup->context();
  v8::Context::Scope context_scope(context);
  v8::TryCatch outer(isolate);
  v8::Local<v8::String> key = v8::String::NewFromUtf8(isolate, name).ToLocalChecked();
  v8::Local<v8::Value> fn;
  if (!context->Global()->Get(context, key).ToLocal(&fn) || !fn->IsFunction()) {
    t_last = "Error: missing Node.js adapter function";
    return false;
  }
  std::vector<v8::Local<v8::Value>> args;
  for (int i = 0; i < count; ++i) {
    v8::Local<v8::String> arg;
    if (!v8::String::NewFromUtf8(isolate, strings[i]).ToLocal(&arg)) {
      t_last = "Error: cannot convert argument to a Node.js string";
      return false;
    }
    args.push_back(arg);
  }
  v8::Local<v8::Value> result;
  {
    node::CallbackScope callback(isolate, context->Global(), {0, 0});
    v8::TryCatch caught(isolate);
    if (!fn.As<v8::Function>()->Call(context, context->Global(), count, args.data()).ToLocal(&result)) {
      t_last = "Error: Node.js call failed";
      if (caught.HasCaught()) {
        v8::String::Utf8Value error(isolate, caught.Exception());
        if (*error) t_last.assign(*error, error.length());
      }
      return false;
    }
  }
  bool ok = true;
#ifdef KRAIT_NPM_EVENT_LOOP
  if (result->IsPromise()) {
    v8::Local<v8::Promise> pending = result.As<v8::Promise>();
    uv_loop_t* loop = g_setup->event_loop();
    while (pending->State() == v8::Promise::kPending) {
      g_platform->DrainTasks(isolate);
      isolate->PerformMicrotaskCheckpoint();
      if (pending->State() != v8::Promise::kPending) break;
      if (!uv_loop_alive(loop)) {
        t_last = "npm promise is pending with no active event loop work";
        return false;
      }
      uv_run(loop, UV_RUN_ONCE);
    }
    ok = pending->State() == v8::Promise::kFulfilled;
    result = pending->Result();
  }
#endif
  v8::String::Utf8Value text(isolate, result);
  if (!*text) {
    t_last = "Error: cannot convert Node.js result to text";
    return false;
  }
  t_last.assign(*text, text.length());
  return ok;
}

}  // namespace

extern "C" {

int krait_node_start(void) {
  std::lock_guard<std::mutex> lock(g_start_mutex);
  return start();
}

const char* krait_node_run(const char* code) {
  std::lock_guard<std::mutex> lock(g_start_mutex);
  invoke("__krait_run__", 1, &code);
  return t_last.c_str();
}

int krait_node_call(const char* package, const char* member, const char* json, void** out) {
  std::lock_guard<std::mutex> lock(g_start_mutex);
  if (!*KRAIT_NPM_ANCHOR) {
    t_last = "build this program with a Krait npm installation";
    *out = t_last.data();
    return 0;
  }
  const char* args[] = {KRAIT_NPM_ANCHOR, package, member, json};
  std::fflush(stdout);
  bool ok = invoke("__krait_call__", 4, args);
  if (!ok) {
    for (size_t pos = 0; (pos = t_last.find('\0', pos)) != std::string::npos; pos += 2)
      t_last.replace(pos, 1, "\\0");
  }
  *out = t_last.data();
  return ok;
}

const char* krait_node_version(void) {
  static std::string version = std::string("Node.js embedded, V8 ") + v8::V8::GetVersion();
  return version.c_str();
}

int krait_node_stop(void) {
  std::lock_guard<std::mutex> lock(g_start_mutex);
  if (!g_started) return 0;
  node::Environment* env = g_setup->env();
  {
    v8::Locker locker(g_setup->isolate());
    v8::Isolate::Scope isolate_scope(g_setup->isolate());
    v8::HandleScope handle_scope(g_setup->isolate());
    v8::Context::Scope context_scope(g_setup->context());
    node::Stop(env);
  }
  g_setup.reset();
  v8::V8::Dispose();
  v8::V8::DisposePlatform();
  node::TearDownOncePerProcess();
  g_started = false;
  return 0;
}

}  // extern "C"
