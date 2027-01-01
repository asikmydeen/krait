#define NAPI_VERSION 8
#include <node_api.h>
#include <pthread.h>
#include "saanru_compute.h"

/* Worker environments may exit while another environment uses this addon. */
static pthread_mutex_t gate = PTHREAD_MUTEX_INITIALIZER;

static void cleanup(void *unused) {
    (void)unused;
    pthread_mutex_lock(&gate);
    saanru_compute_shutdown();
    pthread_mutex_unlock(&gate);
}

static int view(napi_env env, napi_value value, uint32_t **data, size_t *length) {
    napi_typedarray_type type;
    napi_value buffer;
    void *ptr;
    bool ordinary, detached;
    if (napi_get_typedarray_info(env, value, &type, length, &ptr, &buffer, NULL) != napi_ok ||
        type != napi_uint32_array ||
        napi_is_arraybuffer(env, buffer, &ordinary) != napi_ok || !ordinary ||
        napi_is_detached_arraybuffer(env, buffer, &detached) != napi_ok || detached)
        return 0;
    *data = ptr;
    return 1;
}

static napi_value map_into(napi_env env, napi_callback_info info) {
    napi_value args[2];
    size_t argc = 2, n, capacity;
    uint32_t *src, *dst;
    if (napi_get_cb_info(env, info, &argc, args, NULL, NULL) != napi_ok ||
        argc < 2 || !view(env, args[0], &src, &n) || !view(env, args[1], &dst, &capacity)) {
        napi_throw_type_error(env, NULL, "expected two unshared attached Uint32Arrays");
        return NULL;
    }
    char error[1024] = {0};
    pthread_mutex_lock(&gate);
    int rc = saanru_compute_map_into(src, n, dst, capacity, error, sizeof error);
    pthread_mutex_unlock(&gate);
    if (rc) {
        napi_throw_error(env, NULL, *error ? error : "compute failed");
        return NULL;
    }
    return args[1];
}

NAPI_MODULE_INIT() {
    napi_value fn;
    if (napi_create_function(env, "mapInto", NAPI_AUTO_LENGTH, map_into, NULL, &fn) != napi_ok ||
        napi_set_named_property(env, exports, "mapInto", fn) != napi_ok ||
        napi_add_env_cleanup_hook(env, cleanup, NULL) != napi_ok) {
        napi_throw_error(env, NULL, "cannot initialize compute adapter");
        return NULL;
    }
    return exports;
}
