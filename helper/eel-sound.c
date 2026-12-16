/* Plays raw sound from standard input through the Kindle's own GStreamer.
 *
 * The sound is always signed 16-bit little-endian stereo at 44.1 kHz: Amazon's
 * mixersink, the only way to Bluetooth on most Kindles, stays silent for anything else.
 *
 * Nothing is linked against but libc and libdl. Firmware before 5.19 has GStreamer 0.10
 * and later firmware has 1.0, so whichever is there is loaded when this starts.
 *
 *   eel-sound         play standard input until it ends
 *   eel-sound probe   say which library and output would be used
 */
#include <dlfcn.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

/* The same in both versions of GStreamer. */
enum { STATE_NULL = 1, STATE_PLAYING = 4, CHANGE_FAILURE = 0 };
enum { MESSAGE_EOS = 1, MESSAGE_ERROR = 2 };

static volatile sig_atomic_t stop;
static void on_signal(int n) { (void)n; stop = 1; }

int main(int argc, char **argv) {
    int old = 0;
    void *lib = dlopen("libgstreamer-1.0.so.0", RTLD_NOW | RTLD_GLOBAL);
    if (!lib) {
        old = 1;
        lib = dlopen("libgstreamer-0.10.so.0", RTLD_NOW | RTLD_GLOBAL);
    }
    if (!lib) {
        fprintf(stderr, "no GStreamer here: %s\n", dlerror());
        return 2;
    }

#define NEED(ret, name, ...) \
    ret (*name)(__VA_ARGS__) = (ret (*)(__VA_ARGS__))dlsym(lib, #name); \
    if (!name) { fprintf(stderr, "GStreamer has no %s\n", #name); return 2; }
    NEED(void, gst_init, int *, char ***)
    NEED(void *, gst_element_factory_find, const char *)
    NEED(void *, gst_parse_launch, const char *, void **)
    NEED(int, gst_element_set_state, void *, int)
    NEED(void *, gst_element_get_bus, void *)
    NEED(void *, gst_bus_poll, void *, int, long long)
    NEED(void *, gst_message_get_structure, void *)

    gst_init(NULL, NULL);
    const char *sink = NULL;
    if (gst_element_factory_find("mixersink")) sink = "mixersink";
    else if (gst_element_factory_find("alsasink")) sink = "alsasink";
    if (!sink) {
        fprintf(stderr, "this Kindle has no sound output\n");
        return 3;
    }
    if (argc > 1 && !strcmp(argv[1], "probe")) {
        printf("%s %s\n", old ? "0.10" : "1.0", sink);
        return 0;
    }

    char line[512];
    snprintf(line, sizeof line,
             "fdsrc fd=0 blocksize=4096 ! %s ! queue max-size-time=0 max-size-buffers=0 max-size-bytes=65536 ! %s",
             old ? "audio/x-raw-int,endianness=1234,signed=true,width=16,depth=16,rate=44100,channels=2"
                 : "audio/x-raw,format=S16LE,layout=interleaved,rate=44100,channels=2",
             sink);
    void *err = NULL;
    void *pipe = gst_parse_launch(line, &err);
    if (!pipe || err) {
        fprintf(stderr, "can't build the sound pipeline\n");
        return 4;
    }

    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_signal;
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGINT, &sa, NULL);

    void *bus = gst_element_get_bus(pipe);
    int bad = gst_element_set_state(pipe, STATE_PLAYING) == CHANGE_FAILURE;
    /* Both at once, because gst_bus_poll throws away whatever it isn't asked for. An error
     * carries details and a normal end doesn't, which tells them apart in both versions. */
    while (!stop && !bad) {
        void *m = gst_bus_poll(bus, MESSAGE_ERROR | MESSAGE_EOS, 100000000LL);
        if (!m) continue;
        bad = gst_message_get_structure(m) != NULL;
        break;
    }
    gst_element_set_state(pipe, STATE_NULL);
    if (bad) fprintf(stderr, "the sound output stopped working\n");
    /* Not exit(): the firmware's plugins are not always safe to unload. */
    _exit(bad ? 5 : 0);
}
