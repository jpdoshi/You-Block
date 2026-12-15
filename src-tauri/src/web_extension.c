#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <webkit2/webkit-web-extension.h>

static GMutex sock_lock;
static int sock_fd = -1;
static char sock_path[sizeof(((struct sockaddr_un *)0)->sun_path)];

static void load_socket_path(void) {
    Dl_info info;
    if (!dladdr((void *)load_socket_path, &info) || !info.dli_fname) {
        return;
    }
    const char *slash = strrchr(info.dli_fname, '/');
    if (!slash) {
        return;
    }
    size_t dir_len = (size_t)(slash - info.dli_fname);
    const char *suffix = "/socket-path";
    size_t path_len = dir_len + strlen(suffix) + 1;
    char *cfg_path = malloc(path_len);
    if (!cfg_path) {
        return;
    }
    memcpy(cfg_path, info.dli_fname, dir_len);
    memcpy(cfg_path + dir_len, suffix, strlen(suffix) + 1);

    FILE *f = fopen(cfg_path, "r");
    free(cfg_path);
    if (!f) {
        return;
    }
    if (fgets(sock_path, sizeof(sock_path), f) != NULL) {
        size_t n = strlen(sock_path);
        while (n > 0 && (sock_path[n - 1] == '\n' || sock_path[n - 1] == '\r')) {
            sock_path[--n] = '\0';
        }
    }
    fclose(f);
}

static int ensure_connected(void) {
    if (sock_fd >= 0) {
        return sock_fd;
    }
    if (sock_path[0] == '\0') {
        return -1;
    }
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0) {
        return -1;
    }
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    if (strlen(sock_path) >= sizeof(addr.sun_path)) {
        close(fd);
        return -1;
    }
    strncpy(addr.sun_path, sock_path, sizeof(addr.sun_path) - 1);
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
        close(fd);
        return -1;
    }
    sock_fd = fd;
    return sock_fd;
}

static gboolean send_all(int fd, const uint8_t *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t n = send(fd, buf + off, len - off, MSG_NOSIGNAL);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            return FALSE;
        }
        if (n == 0) {
            return FALSE;
        }
        off += (size_t)n;
    }
    return TRUE;
}

static gboolean recv_all(int fd, uint8_t *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t n = recv(fd, buf + off, len - off, 0);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            return FALSE;
        }
        if (n == 0) {
            return FALSE;
        }
        off += (size_t)n;
    }
    return TRUE;
}

static gboolean query_should_block(
    const char *url,
    const char *source,
    const char *dest,
    const char *accept,
    const char *method
) {
    const char *fields[5] = {
        url ? url : "",
        source ? source : "",
        dest ? dest : "",
        accept ? accept : "",
        method ? method : "GET",
    };
    uint32_t lens[5];
    size_t total = sizeof(lens);
    for (int i = 0; i < 5; i++) {
        size_t len = strlen(fields[i]);
        if (len > UINT32_MAX - total) {
            return FALSE;
        }
        lens[i] = (uint32_t)len;
        total += len;
    }

    uint8_t *buf = malloc(total);
    if (!buf) {
        return FALSE;
    }
    memcpy(buf, lens, sizeof(lens));
    size_t off = sizeof(lens);
    for (int i = 0; i < 5; i++) {
        if (lens[i] > 0) {
            memcpy(buf + off, fields[i], lens[i]);
            off += lens[i];
        }
    }

    gboolean block = FALSE;
    g_mutex_lock(&sock_lock);
    for (int attempt = 0; attempt < 2; attempt++) {
        int fd = ensure_connected();
        if (fd < 0) {
            break;
        }
        uint8_t reply = 0;
        if (send_all(fd, buf, total) && recv_all(fd, &reply, 1)) {
            block = (reply == 1);
            break;
        }
        close(sock_fd);
        sock_fd = -1;
    }
    g_mutex_unlock(&sock_lock);

    free(buf);
    return block;
}

static gboolean is_network_uri(const char *uri) {
    return g_str_has_prefix(uri, "https://")
        || g_str_has_prefix(uri, "http://")
        || g_str_has_prefix(uri, "wss://")
        || g_str_has_prefix(uri, "ws://");
}

static gboolean on_send_request(
    WebKitWebPage *page,
    WebKitURIRequest *request,
    WebKitURIResponse *redirected_response,
    gpointer user_data
) {
    (void)redirected_response;
    (void)user_data;

    const gchar *url = webkit_uri_request_get_uri(request);
    if (!url || !is_network_uri(url)) {
        return FALSE;
    }

    const gchar *method = webkit_uri_request_get_http_method(request);
    const gchar *source = webkit_web_page_get_uri(page);
    SoupMessageHeaders *headers = webkit_uri_request_get_http_headers(request);
    const gchar *dest = headers ? soup_message_headers_get_one(headers, "Sec-Fetch-Dest") : NULL;
    const gchar *accept = headers ? soup_message_headers_get_one(headers, "Accept") : NULL;

    return query_should_block(url, source, dest, accept, method);
}

static void on_page_created(
    WebKitWebExtension *extension,
    WebKitWebPage *page,
    gpointer user_data
) {
    (void)extension;
    (void)user_data;
    g_signal_connect(page, "send-request", G_CALLBACK(on_send_request), NULL);
}

G_MODULE_EXPORT void webkit_web_extension_initialize(WebKitWebExtension *extension) {
    g_mutex_init(&sock_lock);
    load_socket_path();
    g_signal_connect(extension, "page-created", G_CALLBACK(on_page_created), NULL);
}
