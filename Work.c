#include "Protocol.h"


#include <stdio.h>
#include <stdlib.h>

#include <errno.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>

int main() {
  int fd = -1;
  while (fd == -1) {
    fd = shm_open(NAME, O_RDWR, 0600);
    
    if (fd < 0 && errno != ENOENT) {
      perror("shm_open()");
      return EXIT_FAILURE;
    }
  }

  ftruncate(fd, SIZE);

  struct Data *data = (struct Data *)
      mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
  //printf("worker: mapped address: %x\n", &data->sem);

 do{

  sem_wait(&data->sem_write);    // when Request.c start initialize sem_write to 1. decrease sem_write to 0. Other write process is blocked. 


  printf("chen update data at %u cycle\n",data->sequence);
  for (int i = 0; i < MAX; ++i) {
    data->data[i] = data->data[i] * 2;
  }
  data->sequence ++;

 sem_post(&data->sem_read);  // when Request.c start initialize sem_read to 0. Increase sem_read to 1. read process is enabled. 
}while(data->sequence <=9); // for test reason, in reality this part will run forever
  
  munmap(data, SIZE);

  close(fd);

  return EXIT_SUCCESS;
}
