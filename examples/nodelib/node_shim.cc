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

#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

namespace {

std::shared_ptr<node::InitializationResult> g_init;
std::unique_ptr<node::MultiIsolatePlatform> g_platform;
std::unique_ptr<node::CommonEnvironmentSetup> g_setup;
std::mutex g_start_mutex;
bool g_started = false;
thread_local std::string t_last;

// Defines globalThis.__krait_run__(src): runs `src` in this context while
// capturing what it writes to stdout, and returns the captured text.
const char* kPrelude = R"JS(
const __krait_vm = require('node:vm');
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
  std::lock_guard<std::mutex> lock(g_start_mutex);
  if (g_started) return 0;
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
  }
  g_started = true;
  return 0;
}

}  // namespace

extern "C" {

int krait_node_start(void) {
  return start();
}

const char* krait_node_run(const char* code) {
  if (start() != 0) {
    return "Error: node failed to start";
  }
  v8::Isolate* isolate = g_setup->isolate();
  v8::Locker locker(isolate);
  v8::Isolate::Scope isolate_scope(isolate);
  v8::HandleScope handle_scope(isolate);
  v8::Local<v8::Context> context = g_setup->context();
  v8::Context::Scope context_scope(context);
  v8::Local<v8::String> key = v8::String::NewFromUtf8(isolate, "__krait_run__", v8::NewStringType::kNormal).ToLocalChecked();
  v8::Local<v8::Value> fn_val;
  if (!context->Global()->Get(context, key).ToLocal(&fn_val)) {
    return "Error: __krait_run__ missing";
  }
  v8::Local<v8::Function> fn = fn_val.As<v8::Function>();
  v8::TryCatch try_catch(isolate);
  v8::Local<v8::Value> arg;
  if (!v8::String::NewFromUtf8(isolate, code, v8::NewStringType::kNormal).ToLocal(&arg)) {
    return "Error: cannot convert code to string";
  }
  v8::MaybeLocal<v8::Value> result = fn->Call(context, context->Global(), 1, &arg);
  std::string out;
  if (result.IsEmpty()) {
    v8::String::Utf8Value ex(isolate, try_catch.Exception());
    out = std::string("Error: ") + (*ex ? *ex : "unknown");
  } else {
    v8::String::Utf8Value utf8(isolate, result.ToLocalChecked());
    out = *utf8 ? *utf8 : "";
  }
  // Thread-local so another thread's call cannot invalidate this pointer.
  t_last = out;
  return t_last.c_str();
}

const char* krait_node_version(void) {
  static std::string version = std::string("Node.js embedded, V8 ") + v8::V8::GetVersion();
  return version.c_str();
}

int krait_node_stop(void) {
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
