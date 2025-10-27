#ifndef PROTOCOL_H
#define PROTOCOL_H
#define MAX 500    // 500*6ms = 3 seconds 30M bytes data to be shared 
#define FrameLength 60200
#define DataLength  30100000// 500*60200


#include <semaphore.h>
#include <inttypes.h>

struct Data {
  sem_t sem_read;
  sem_t sem_write;
  uint64_t sequence;
  char data[DataLength];
}__attribute__((packed));

#define NAME "/shmem-MUX_3"


#define SIZE (sizeof(struct Data))

#endif  /* PROTOCOL_H */
