#include "Protocol.h"

#include <semaphore.h>
#include <stdio.h>
#include <stdlib.h>

#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>

#include <arpa/inet.h>
#include <netinet/in.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <inttypes.h>
#include "Linuxtimestamp.h"
#include <pthread.h>
#include "Protocol.h"
#include <errno.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>

int main() {

    uint64_t dwDataTime;
  shm_unlink(NAME);
  int fd = shm_open(NAME, O_CREAT | O_EXCL | O_RDWR, 0600);
  if (fd < 0) {
    perror("shm_open()");
    return EXIT_FAILURE;
  }

  ftruncate(fd, SIZE);

  struct Data *data = (struct Data *)
      mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
 // printf("request: mapped address: %x\n", &data->sem);
  data->sequence =0;
  
  
  sem_init(&data->sem_read,1,0);
  sem_init(&data->sem_write,1,1);

  
while(1){
  sem_wait(&data->sem_read);
   
  
    printf("data sequence is %lu\n",data->sequence );
    memcpy(&dwDataTime,&data->data[8],8);
                
                   struct tm *info;
                   info = GetTimeAndDate(dwDataTime);
                   printf("Current local time and date: %s", asctime(info));
                   int Reminder = dwDataTime%1000;
                
                   printf(" milliseconds:%d\n", Reminder);


    
  sem_post(&data->sem_write);

  
}
  munmap(data, SIZE);

  close(fd);

  shm_unlink(NAME);

  return EXIT_SUCCESS;
}
