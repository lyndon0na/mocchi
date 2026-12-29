#pragma once

#ifdef __cplusplus
extern "C" {
#endif

typedef int (*MocchiSniffPollCallback)(void *userdata);
typedef void (*MocchiSniffResultCallback)(const char *id,
                                       const char *outcome_json,
                                       void *userdata);

void mocchi_sniff_install_message_handler(void);
int mocchi_sniff_initialize_webengine(void);
int mocchi_sniff_run(int argc,
                  char **argv,
                  int wake_fd,
                  MocchiSniffPollCallback poll_callback,
                  void *userdata);
int mocchi_sniff_submit(const char *id,
                     const char *page_url,
                     const char *headers_json,
                     int timeout_ms,
                     MocchiSniffResultCallback result_callback,
                     void *userdata);
int mocchi_sniff_cancel(const char *id);

#ifdef __cplusplus
}
#endif
