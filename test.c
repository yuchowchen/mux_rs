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
#include <sys/stat.h>
#include <fcntl.h>
#include <math.h>

// add log files, write to log when errors appear 20180924



bool bData_ready = false;
uint32_t pack_cnt=0;
struct Data *data;

pthread_mutex_t lock_x;

char ptr_read[DataLength];
char ptr_write[DataLength];

struct timespec delay;

uint64_t dwDateTime2;
uint64_t dwFrameNo2;



void *thr_func(void *arg){
    FILE *fdmux2 = NULL;
      fdmux2 = fopen("./mux2.log","a");

      fprintf(fdmux2, "%s\n","mux2.log record start..." );
      fclose(fdmux2);
  

    for(;;){

       
        pthread_mutex_lock(&lock_x);

        if(bData_ready){           //bData is a flag to mark the memory data is ready to share
            bData_ready = false;  // cycle time = 3 seconds every change of this bool variable.
            pthread_mutex_unlock(&lock_x);
        
        sem_wait(&data->sem_write);

        memcpy(&data->data,ptr_write,DataLength);

        data->sequence ++;

      fdmux2= fopen("./mux2.log","a");


      
      for(int z=0;z<500;z++){
       memcpy(&dwFrameNo2,&data->data[z*FrameLength],8);
       memcpy(&dwDateTime2,&data->data[8+z*FrameLength],8);

       fprintf(fdmux2, "%d  ",z ); 
       fprintf(fdmux2, "%lu  ", (uint64_t)dwFrameNo2);
    
       fprintf(fdmux2, "%lu\n",(uint64_t)dwDateTime2 );
                 
    }
      
      fclose(fdmux2);

      sem_post(&data->sem_read);
      
   
      }
        else
          pthread_mutex_unlock(&lock_x);
     

        clock_nanosleep(CLOCK_MONOTONIC,0,&delay,NULL);


    }
}




int main(int argc, char *argv[]) {

  time_t rawtime;
  struct tm * rawtimeinfo;

 time(&rawtime);
 rawtimeinfo = localtime(&rawtime);

  delay.tv_sec=0;
  delay.tv_nsec = 500000000; //sleep for 500 ms

  //open and write to the log files mux.log
  FILE *fdmux = NULL;
  fdmux = fopen("./mux.log","a");

  fprintf(fdmux, "%s\n","mux.log receive start..." );
  fprintf(fdmux, "Current time is %s\n",asctime(rawtimeinfo) );
  fclose(fdmux);




	// port to start the server on
	int SERVER_PORT = 11000;

	// socket address used for the server
	struct sockaddr_in server_address;
	memset(&server_address, 0, sizeof(server_address));
	server_address.sin_family = AF_INET;

	// htons: host to network short: transforms a value in host byte
	// ordering format to a short value in network byte ordering format
	server_address.sin_port = htons(SERVER_PORT);

	// htons: host to network long: same as htons but to long
	server_address.sin_addr.s_addr = htonl(INADDR_ANY);

	// create a UDP socket, creation returns -1 on failure
	int sock;
	if ((sock = socket(PF_INET, SOCK_DGRAM, 0)) < 0) {
		printf("could not create socket\n");
		return 1;
	}

	// bind it to listen to the incoming connections on the created server
	// address, will return -1 on error
	if ((bind(sock, (struct sockaddr *)&server_address,
	          sizeof(server_address))) < 0) {
		printf("could not bind socket\n");
		return 1;
	}

	// socket address used to store client address
	struct sockaddr_in client_address,client_address2;
	memset(&client_address, 0, sizeof(client_address));
    memset(&client_address2,0,sizeof(client_address2));
	int client_address_len = 0;
    int client_address_len2=0;
    uint32_t recvBufSize;

     int x=1024*1024;
     if(setsockopt(sock,SOL_SOCKET,SO_RCVBUF,&x,sizeof(x))==-1){
        printf("setsockopt failure\n");
     }
     else{
        printf("setsockopt OK!\n");
     }

    int n=0;
    uint64_t middlecalc;
    uint64_t packnum;

    uint64_t missedpack[2];
    uint64_t receivedpack[2];
   for(int p=0;p<2;p++)
   {
     missedpack[p]=0;
     receivedpack[p]=0;
   }

    uint64_t index_missed =0;
    bool firstPack,first_missing;
    
    firstPack=true;
    first_missing = true;
    packnum=0;
    middlecalc=0;   

    
    uint64_t dwDataTime;

    // thread to proceed received UDP packets

    pthread_t thread_id;
    



    //shared memory
     
     
  int fd = -1;
  while (fd == -1) {
     

    fd = shm_open(NAME, O_RDWR, 0600);
    if (fd < 0 && errno != ENOENT) {
      perror("shm_open()");
      return EXIT_FAILURE;
    }
  }

  ftruncate(fd, SIZE);
  
   data = (struct Data *)mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);

   char buffer[600000];
   char buffer_send[16];
   int portnum,j;
   memset(buffer,0,sizeof(buffer));
   memset(buffer_send,0,sizeof(buffer_send));

    pthread_mutex_init(&lock_x,NULL); //intialize pthread mutex
    
    pthread_create(&thread_id,NULL,&thr_func,NULL);
   
	// run indefinitely for UDP receiving and sending back 
	while (true) {
		
	
	       int len = recvfrom(sock, buffer,sizeof(buffer) , 0,
		                   (struct sockaddr *)&client_address,
		                   &client_address_len);
          portnum = ntohs(client_address.sin_port);
          //printf("received from client %s port %d \n", inet_ntoa(client_address.sin_addr),portnum);
          //printf("received length is :------------------%d\n",len );

          if(len==FrameLength) {
               if(portnum==1001){
        	       memcpy(&middlecalc,&buffer[0],8);
        		     printf("received package number:%lu\n",(uint64_t)middlecalc );

        	         if (firstPack)
        		          {
        			           packnum=middlecalc;  // middlecalc is the received package number. packnum is the wanted pack number.
        			           firstPack=false;
        		          }

                      memcpy(&buffer_send[0],&packnum,8);
                      memcpy(&buffer_send[8],&middlecalc,8);

                   
                      
        	         	if (packnum!=middlecalc)
        	           	{
                        fdmux = fopen("./mux.log","a");
                   
        			           //printf("missing package :%lu\n",packnum);
                        //printf("received package number:%lu\n",(uint64_t)middlecalc );
                        fprintf(fdmux, "********missing package:%lu\n",packnum );
                        fprintf(fdmux, "received package number:%lu******\n", (uint64_t)middlecalc );
                   
                        missedpack[index_missed] = packnum;  // save missed packet number
                        receivedpack[index_missed] = middlecalc; // save received packet number

                       

                        packnum=middlecalc;

                        memcpy(&dwDataTime,&buffer[8],8);
                
                        struct tm *info;
                        info = GetTimeAndDate((946656000000000000+dwDataTime)/1000000);
                        //printf("Current local time and date: %s", asctime(info));
                        fprintf(fdmux, "Current lcoal time and date:%s\n",asctime(info) );

                        //int Reminder = dwDataTime%1000000;
                
                        //printf(" milliseconds:%d\n", Reminder);
                        //fprintf(fdmux, "milliseconds:%d\n",Reminder );

                        //2nd time resent lossing packets with very short time disturbance

                        fprintf(fdmux,"------------current index_missed is: %lu-----------------\n",index_missed);
                        fprintf(fdmux,"------------missedpack[0] is: %lu---------receivedpack[0] is: %lu--------\n",missedpack[0],receivedpack[0]);
                        fprintf(fdmux,"------------missedpack[1] is: %lu---------receivedpack[1] is: %lu--------\n",missedpack[1],receivedpack[1]);

                       
                       
                        fclose(fdmux);

                      }

        		        packnum++;  // control the send and resend of frame

        	     }

              if(portnum==1002){
                memcpy(&middlecalc,&buffer[0],8);
                //printf("resended by Mux package number:%lu\n",(uint64_t)middlecalc );

                fdmux = fopen("./mux.log","a");
                fprintf(fdmux, "received MUX resent package number:%lu\n", (uint64_t)middlecalc);
                fclose(fdmux);   

              }

            if(pack_cnt==(MAX)){
                
                pack_cnt =0;    
                 pthread_mutex_lock(&lock_x);
                bData_ready = true;
                //swap(&ptr_write,&ptr_read);
                memcpy(&ptr_write[0],&ptr_read[0],DataLength); 
                pthread_mutex_unlock(&lock_x);

            }  
            
            uint32_t offset = pack_cnt * FrameLength;
            memcpy(&ptr_read[0]+offset,&buffer[0],FrameLength); 

            pack_cnt++; // no matter received package is resent or normal frames. just increase it.

        }
    }

    
	return 0;
}
	