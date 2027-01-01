/* Encrypted connections of a phone for `tls_phone.c`, which says how the two work together. The system makes the connection, and what comes and goes travels over a pair of sockets: this has one
   end, and the program the other. */
#import <Foundation/Foundation.h>
#import <Network/Network.h>
#import <Security/Security.h>
#include <arpa/inet.h>
#include <dns_sd.h>
#include <sys/socket.h>

/* What the program reads first, in `tls_phone.c` too: how it went, and with whom it talks, or what is wrong. */
enum { WIRE_OPEN, WIRE_NOT_CONNECTED, WIRE_REFUSED };
typedef struct { uint8_t what, version; union { struct sockaddr_in6 other; char why[300]; } is; } saanru_wire_said;

/* What is found out on the way. The connection keeps this, so it has nothing that keeps the connection. */
@interface KTFound : NSObject { @public NSError* refused; _Atomic bool had_goodbye; }
@end
@implementation KTFound
@end

/* Somebody on the way can end a connection, but not say goodbye, as that is encrypted. The system does not tell the two apart, so this looks at the records below TLS: the last one has to be an
   alert. Since TLS 1.3 only its size shows that, which is the one of two bytes with their kind and their seal. */
static nw_protocol_definition_t kt_records(void) {
    static nw_protocol_definition_t all;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        all = nw_framer_create_definition("saanru.records", NW_FRAMER_CREATE_FLAGS_DEFAULT, ^nw_framer_start_result_t(nw_framer_t framer) {
            KTFound* found = nw_framer_options_copy_object_value(nw_framer_copy_options(framer), "found");
            __block struct { uint8_t head[5]; size_t have, left; } r = { .have = 0 };
            nw_framer_set_input_handler(framer, ^size_t(nw_framer_t f) {
                for (;;) {
                    __block size_t size = 0;
                    __block bool is_end = false;
                    bool is_any = nw_framer_parse_input(f, 1, 65536, NULL, ^size_t(uint8_t* b, size_t n, bool is_last) {
                        size = n;
                        is_end = is_last;
                        for (size_t i = 0; i < n;) {
                            /* Whatever begins after a goodbye has to end as well. */
                            if (!r.have) found->had_goodbye = false;
                            if (r.have < 5) { r.head[r.have++] = b[i++]; if (r.have == 5) r.left = (size_t)r.head[3] << 8 | r.head[4]; }
                            else { size_t part = MIN(r.left, n - i); r.left -= part; i += part; }
                            if (r.have < 5 || r.left) continue;
                            r.have = 0;
                            found->had_goodbye = r.head[0] == 21 || (r.head[0] == 23 && (r.head[3] << 8 | r.head[4]) == 19);
                        }
                        return 0;
                    });
                    if (!is_any || (!size && !is_end)) return 0;
                    if (!nw_framer_deliver_input_no_copy(f, size, nw_framer_message_create(f), is_end) || is_end) return 0;
                }
            });
            nw_framer_set_output_handler(framer, ^(nw_framer_t f, nw_framer_message_t m, size_t n, bool is_last) { nw_framer_write_output_no_copy(f, n); });
            return nw_framer_start_result_ready;
        });
    });
    return all;
}

/* The same words as OpenSSL has for it. */
static const char* kt_refused(NSError* e) {
    switch (e.code) {
    case errSecHostNameMismatch: return "hostname mismatch";
    case errSecCertificateExpired: return "certificate has expired";
    case errSecCertificateNotValidYet: return "certificate is not yet valid";
    case errSecCertificateRevoked: return "certificate revoked";
    case errSecNotTrusted: case errSecCreateChainFailed: return "nobody whom the system trusts answers for it";
    }
    return e.localizedDescription.UTF8String ?: "it is not valid";
}

/* Those that the program has closed, and that still have something to say. */
static dispatch_group_t kt_leaving;
static void kt_wait_for_them(void) { dispatch_group_wait(kt_leaving, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)); }

/* All of one is on its own queue, but for `lost`. It lives as long as the program or something of the system has it. */
@interface KTWire : NSObject { @public nw_connection_t to; dispatch_queue_t queue; dispatch_io_t near; KTFound* found; int fd; bool is_open, is_over, is_left, has_said_all, has_heard_all; _Atomic int lost; }
@end
@implementation KTWire
/* This always has room, as it is the first. */
- (void)tell:(const saanru_wire_said*)said { if (send(fd, said, sizeof *said, 0) != sizeof *said) [self end]; }
- (void)tell:(uint8_t)what why:(const char*)why {
    saanru_wire_said said = { .what = what };
    snprintf(said.is.why, sizeof said.is.why, "%s", why);
    [self tell:&said];
}
- (void)tellOpen {
    saanru_wire_said said = { .what = WIRE_OPEN };
    nw_protocol_metadata_t tls = nw_connection_copy_protocol_metadata(to, nw_protocol_copy_tls_definition());
    if (tls) said.version = sec_protocol_metadata_get_negotiated_tls_protocol_version(nw_tls_copy_sec_protocol_metadata(tls)) == tls_protocol_version_TLSv13 ? 3 : 2;
    nw_path_t path = nw_connection_copy_current_path(to);
    nw_endpoint_t end = path ? nw_path_copy_effective_remote_endpoint(path) : nil;
    const struct sockaddr* a = end && nw_endpoint_get_type(end) == nw_endpoint_type_address ? nw_endpoint_get_address(end) : NULL;
    if (a) memcpy(&said.is.other, a, MIN((size_t)a->sa_len, sizeof said.is.other));
    [self tell:&said];
}
- (void)fail:(nw_error_t)e {
    int code = e ? nw_error_get_error_code(e) : ECONNABORTED;
    nw_error_domain_t from = e ? nw_error_get_error_domain(e) : nw_error_domain_posix;
    char why[300];
    if (found->refused) {
        snprintf(why, sizeof why, "its certificate was refused: %s", kt_refused(found->refused));
        [self tell:WIRE_REFUSED why:why];
    } else if (from == nw_error_domain_tls) {
        NSString* said = CFBridgingRelease(SecCopyErrorMessageString(code, NULL));
        bool is_end = code == errSSLClosedAbort || code == errSSLClosedNoNotify || code == errSSLClosedGraceful;
        [self tell:WIRE_REFUSED why:is_end ? "the other side ended the connection" : said.UTF8String ?: "it was refused"];
    } else if (from == nw_error_domain_dns) {
        [self tell:WIRE_NOT_CONNECTED why:code == kDNSServiceErr_PolicyDenied ? "the program may not use the local network; its user can allow that in the settings" : "no address is known for this name"];
    } else [self tell:WIRE_NOT_CONNECTED why:strerror(code)];
    [self end];
}
- (void)end {
    if (is_over) return;
    is_over = true;
    nw_connection_cancel(to);
    /* The program has its end as long as it wants to. Here the socket is closed when nothing uses it any more. */
    shutdown(fd, SHUT_RDWR);
    dispatch_io_close(near, DISPATCH_IO_STOP);
    if (is_left) dispatch_group_leave(kt_leaving);
}
/* What came is not all there is. The program asks for that once it has read what there was. */
- (void)loses:(nw_error_t)e { lost = e && nw_error_get_error_domain(e) == nw_error_domain_posix ? nw_error_get_error_code(e) : ECONNRESET; }
/* From the net to the program, as fast as that reads. */
- (void)hear {
    nw_connection_receive(to, 1, 65536, ^(dispatch_data_t data, nw_content_context_t context, bool is_last, nw_error_t e) {
        bool is_end = e || (is_last && (!context || nw_content_context_get_is_final(context)));
        void (^then)(void) = ^{
            /* The number of its socket can be that of another one by then. */
            if (self->is_over) return;
            if (!is_end) { [self hear]; return; }
            self->has_heard_all = true;
            if (e || !self->found->had_goodbye) [self loses:e];
            shutdown(self->fd, SHUT_WR);
            if (self->has_said_all || e) [self end];
        };
        if (!data) { then(); return; }
        dispatch_io_write(self->near, 0, data, self->queue, ^(bool is_done, dispatch_data_t rest, int error) { if (error) [self end]; else if (is_done) then(); });
    });
}
/* The other way. The next part waits until this one is on its way. */
- (void)say {
    __block size_t size = 0;
    dispatch_group_t sent = dispatch_group_create();
    dispatch_io_read(near, 0, 65536, queue, ^(bool is_done, dispatch_data_t data, int error) {
        size_t n = data ? dispatch_data_get_size(data) : 0;
        size += n;
        if (n) {
            dispatch_group_enter(sent);
            nw_connection_send(self->to, data, NW_CONNECTION_DEFAULT_STREAM_CONTEXT, false, ^(nw_error_t e) { dispatch_group_leave(sent); });
        }
        if (!is_done || self->is_over) return;
        if (error) { [self end]; return; }
        dispatch_group_notify(sent, self->queue, ^{ if (size == 65536) [self say]; else [self sayEnd]; });
    });
}
/* The program says nothing more. It may still read, unless it has closed its end: then nobody waits for what comes. */
- (void)sayEnd {
    if (is_over) return;
    nw_connection_send(to, NULL, NW_CONNECTION_FINAL_MESSAGE_CONTEXT, true, ^(nw_error_t e) {
        self->has_said_all = true;
        if (self->has_heard_all || self->is_left || e) [self end];
    });
}
- (void)begin {
    nw_connection_set_queue(to, queue);
    nw_connection_set_state_changed_handler(to, ^(nw_connection_state_t state, nw_error_t e) {
        if (self->is_over) return;
        if (state == nw_connection_state_ready && !self->is_open) {
            self->is_open = true;
            [self tellOpen];
            [self hear];
            [self say];
        } else if (state == nw_connection_state_failed || (state == nw_connection_state_waiting && e && !self->is_open)) {
            /* One that waits would try again when the phone has another network. The program decides about that. */
            if (!self->is_open) { [self fail:e]; return; }
            if (!self->has_heard_all) [self loses:e];
            [self end];
        }
    });
    nw_connection_start(to);
}
@end

/* The certificates in a PEM file, or NULL: then `why` says what is wrong. */
void* saanru_wire_certificates(const char* path, void* before, char* why, size_t room) {
    @autoreleasepool {
        NSMutableArray* all = before ? (__bridge_transfer NSMutableArray*)before : [NSMutableArray new];
        NSError* e = nil;
        NSString* text = [NSString stringWithContentsOfFile:@(path) encoding:NSUTF8StringEncoding error:&e];
        NSUInteger was = all.count;
        NSScanner* s = [NSScanner scannerWithString:text ?: @""];
        while ([s scanUpToString:@"-----BEGIN CERTIFICATE-----" intoString:NULL] || !s.atEnd) {
            NSString* part = nil;
            if (![s scanString:@"-----BEGIN CERTIFICATE-----" intoString:NULL] || ![s scanUpToString:@"-----END CERTIFICATE-----" intoString:&part]) break;
            NSData* der = [[NSData alloc] initWithBase64EncodedString:part options:NSDataBase64DecodingIgnoreUnknownCharacters];
            id one = der ? CFBridgingRelease(SecCertificateCreateWithData(NULL, (__bridge CFDataRef)der)) : nil;
            if (one) [all addObject:one];
        }
        if (all.count == was) {
            NSError* under = e.userInfo[NSUnderlyingErrorKey];
            snprintf(why, room, "%s", !text && [under.domain isEqualToString:NSPOSIXErrorDomain] ? strerror((int)under.code) : "there is no certificate in it");
            if (!was) return NULL;
        } else why[0] = 0;
        return (__bridge_retained void*)all;
    }
}
void saanru_wire_forget(void* certificates) { if (certificates) CFRelease(certificates); }

/* Connects, and takes `fd`, which is one end of a pair. */
void* saanru_wire_open(int fd, const char* host, const char* port, const char* protocol, bool trusts_all, void* certificates) {
    @autoreleasepool {
        static dispatch_once_t once;
        dispatch_once(&once, ^{ kt_leaving = dispatch_group_create(); atexit(kt_wait_for_them); });
        NSArray* more = (__bridge NSArray*)certificates;
        NSArray* own = more ? [more copy] : nil;
        KTFound* found = [KTFound new];
        KTWire* w = [KTWire new];
        w->found = found;
        w->queue = dispatch_queue_create("saanru.wire", DISPATCH_QUEUE_SERIAL);
        w->fd = fd;
        w->near = dispatch_io_create(DISPATCH_IO_STREAM, fd, w->queue, ^(int error) { close(fd); });
        dispatch_io_set_low_water(w->near, 1);
        nw_parameters_t how = nw_parameters_create_secure_tcp(NW_PARAMETERS_DISABLE_PROTOCOL, ^(nw_protocol_options_t tcp) { nw_tcp_options_set_no_delay(tcp, true); });
        nw_protocol_options_t records = nw_framer_create_options(kt_records()), tls = nw_tls_create_options();
        nw_framer_options_set_object_value(records, "found", found);
        sec_protocol_options_t o = nw_tls_copy_sec_protocol_options(tls);
        sec_protocol_options_set_min_tls_protocol_version(o, tls_protocol_version_TLSv12);
        sec_protocol_options_set_tls_server_name(o, host);
        if (protocol[0]) sec_protocol_options_add_tls_application_protocol(o, protocol);
        /* The system would ask the same, but does not say what it finds. */
        NSString* name = @(host);
        sec_protocol_options_set_verify_block(o, ^(sec_protocol_metadata_t m, sec_trust_t given, sec_protocol_verify_complete_t then) {
            if (trusts_all) { then(true); return; }
            SecTrustRef trust = sec_trust_copy_ref(given);
            id policy = CFBridgingRelease(SecPolicyCreateSSL(true, (__bridge CFStringRef)name));
            SecTrustSetPolicies(trust, (__bridge CFTypeRef)policy);
            if (own) {
                SecTrustSetAnchorCertificates(trust, (__bridge CFArrayRef)own);
                SecTrustSetAnchorCertificatesOnly(trust, false);
            }
            CFErrorRef e = NULL;
            bool is_good = SecTrustEvaluateWithError(trust, &e);
            if (!is_good) found->refused = CFBridgingRelease(e) ?: [NSError errorWithDomain:NSOSStatusErrorDomain code:errSecNotTrusted userInfo:nil];
            then(is_good);
            CFRelease(trust);
        }, w->queue);
        nw_protocol_stack_t stack = nw_parameters_copy_default_protocol_stack(how);
        nw_protocol_stack_prepend_application_protocol(stack, records);
        nw_protocol_stack_prepend_application_protocol(stack, tls);
        w->to = nw_connection_create(nw_endpoint_create_host(host, port), how);
        [w begin];
        return (__bridge_retained void*)w;
    }
}
/* Why what came is not all, or 0. */
int saanru_wire_lost(void* wire) { return ((__bridge KTWire*)wire)->lost; }
/* The program closes its end right after this. What it has said still goes out, unless it gives the connection up. */
void saanru_wire_leave(void* wire, bool gives_up) {
    KTWire* w = (__bridge_transfer KTWire*)wire;
    dispatch_group_enter(kt_leaving);
    dispatch_async(w->queue, ^{
        if (w->is_over) { dispatch_group_leave(kt_leaving); return; }
        w->is_left = true;
        if (gives_up) nw_connection_force_cancel(w->to);
        if (gives_up || w->has_said_all) [w end];
    });
}
