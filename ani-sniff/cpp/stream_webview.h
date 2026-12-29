#pragma once

#ifdef __cplusplus
extern "C" {
#endif

typedef int (*AniSniffPollCallback)(void *userdata);
typedef void (*AniSniffResultCallback)(const char *id,
                                       const char *outcome_json,
                                       void *userdata);

void ani_sniff_install_message_handler(void);
int ani_sniff_initialize_webengine(void);
int ani_sniff_run(int argc,
                  char **argv,
                  int wake_fd,
                  AniSniffPollCallback poll_callback,
                  void *userdata);
int ani_sniff_submit(const char *id,
                     const char *page_url,
                     const char *headers_json,
                     int timeout_ms,
                     AniSniffResultCallback result_callback,
                     void *userdata);
int ani_sniff_cancel(const char *id);

#ifdef __cplusplus
}
#endif
